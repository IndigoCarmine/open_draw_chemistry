//! The minimiser of the Monte Carlo hops on the processor.
//!
//! The library's own search minimises every hop with BFGS, or L-BFGS from 1000 atoms on. Stiff
//! bonds next to soft contacts and turning chains need hundreds to thousands of its steps, and
//! those of BFGS grow with the square of the atoms: with 52 molecules of benzene (624 atoms) most
//! hops ended at the library's 1000 steps, unfinished, after 20 s. The library also has
//! `minimize_aggregate`, which starts L-BFGS from an approximate inverse Hessian of each molecule
//! and takes a tenth of the steps, but a search cannot be told to use it. It can be given a force
//! field, so [`Downhill`] is one that answers with the minimum below: anywhere but at a minimum
//! its energy is that of the minimum `minimize_aggregate` leads to, and rises with the distance
//! from there. The library's first step lands on that minimum, where the energy is the real one
//! and there is no slope.
//!
//! Only for hops, which do not end quite at minima, and with [`TOLERANCE`]. What they find is
//! minimised to the end on the real force field, by [`to_the_end`].

use std::collections::VecDeque;
use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use molecule_optimizer_rs::fast::FastForceField;
use molecule_optimizer_rs::fast::aggregate::{AggregateOptions, minimize_aggregate};
use molecule_optimizer_rs::ff::{self, ContribForceField, ForceField as Field, ForceFieldBuilder};
use molecule_optimizer_rs::optim::{
    self, Algorithm, IterationInfo, MinimizeOptions, MinimizeResult,
};
use molecule_optimizer_rs::tasks::Engine;
use molecule_optimizer_rs::{Error as MoError, Molecule};

use crate::compute;

/// Steps between two looks at whether to stop: `minimize_aggregate` cannot be interrupted. (That it
/// begins anew each time costs no more steps.)
const STRETCH: usize = 50;
/// Steps after which a hop has failed.
const MOST_STEPS: usize = 5000;
/// Largest component of the gradient (kcal/mol/Å) from where the usual minimiser goes on at the
/// end: hardly further. (From 5e-4 its BFGS still made hundreds of steps with 624 atoms.)
const NEAR: f64 = 1.0e-4;
/// Minima remembered: more than there are hops under way.
const KEPT: usize = 256;

/// [`BasinHoppingOptions::hop_grad_tol`] of a search under a [`Downhill`]: only where that has no
/// slope at all is the end. (Its slope elsewhere is a distance.)
///
/// [`BasinHoppingOptions::hop_grad_tol`]: molecule_optimizer_rs::calc::BasinHoppingOptions::hop_grad_tol
pub(super) const TOLERANCE: f64 = 1.0e-12;

/// See the module.
pub(super) struct Downhill {
    tables: Arc<FastForceField>,
    /// Largest component of the gradient (kcal/mol/Å) at what the search takes for a minimum.
    flat: f64,
    /// The minimum the hops start from.
    start: Fall,
    /// Where hops led, and the minimum below. The library asks twice.
    found: Mutex<VecDeque<Fall>>,
    /// Raised to end every minimisation where it is.
    stop: Arc<AtomicBool>,
}

/// From where to which minimum, with its energy.
#[derive(Clone)]
struct Fall {
    from: Arc<[f64]>,
    to: Arc<[f64]>,
    energy: f64,
}

impl Downhill {
    /// For hops from `start`. `None` if `tables` has terms `minimize_aggregate` does not know, or
    /// there is no minimum below `start`, or `setup` is raised before it is reached.
    pub fn new(
        tables: Arc<FastForceField>,
        start: &[f64],
        flat: f64,
        setup: &Arc<AtomicBool>,
        stop: Arc<AtomicBool>,
    ) -> Option<Self> {
        let start = descend(&tables, start, flat, setup)?;
        Some(Self {
            tables,
            flat,
            start,
            found: Mutex::default(),
            stop,
        })
    }

    fn below(&self, from: &[f64]) -> Option<Fall> {
        let lock = || self.found.lock().unwrap_or_else(|e| e.into_inner());
        let known = |fall: &&Fall| *fall.from == *from;
        if let Some(fall) = Some(&self.start).filter(known) {
            return Some(fall.clone());
        }
        if let Some(fall) = lock().iter().find(known) {
            return Some(fall.clone());
        }
        let fall = descend(&self.tables, from, self.flat, &self.stop)?;
        let mut found = lock();
        if found.len() >= KEPT {
            found.pop_front();
        }
        found.push_back(fall.clone());
        Some(fall)
    }
}

fn descend(
    tables: &Arc<FastForceField>,
    from: &[f64],
    flat: f64,
    stop: &Arc<AtomicBool>,
) -> Option<Fall> {
    let (tables, stop, mut to) = (tables.clone(), stop.clone(), from.to_vec());
    // The search still has a rounded step to make: it must end within its own limit.
    let (to, energy) = alone(move || -> Option<_> {
        let energy = fall(&tables, &mut to, 0.9 * flat, &stop)?;
        Some((to, energy))
    })?;
    Some(Fall {
        from: from.into(),
        to: to.into(),
        energy,
    })
}

/// Run `work` on a thread of the calling one's own while that waits. `minimize_aggregate` adds up
/// its blocks in as many portions as its pool has threads, so that its result would depend on
/// that number in the last digits, and a long search on those. (Waiting for a pool the library's
/// thread would take up another chain meanwhile, and be back only once that has ended.) A panic
/// goes on in the calling thread: out of a pool's own it would end the app.
pub(super) fn alone<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    thread_local! {
        static OWN: Option<Engine> = compute::one_thread();
    }
    OWN.with(|own| {
        let Some(own) = own else {
            return work();
        };
        let (send, receive) = std::sync::mpsc::sync_channel(1);
        own.pool().spawn(move || {
            let _ = send.send(catch_unwind(AssertUnwindSafe(work)));
        });
        match receive.recv().expect("it always answers") {
            Ok(done) => done,
            Err(why) => resume_unwind(why),
        }
    })
}

/// Minimise `at` until no component of the gradient exceeds `flat`, and return the energy; `None`
/// if it does not get there, or is stopped: then `at` is as far as it got.
fn fall(tables: &FastForceField, at: &mut [f64], flat: f64, stop: &AtomicBool) -> Option<f64> {
    // One descent: the library's two take twice as long, better spent on more hops.
    let quick = AggregateOptions {
        max_iters: STRETCH,
        grad_tol: flat,
        attempts: 1,
        ..AggregateOptions::default()
    };
    let usual = MinimizeOptions {
        algorithm: Algorithm::Lbfgs(10),
        max_iters: STRETCH,
        rdkit_grad_scaling: false,
        ..MinimizeOptions::default()
    };
    let mut steps = 0;
    while steps < MOST_STEPS && !stop.load(Ordering::Relaxed) {
        let done = minimize_aggregate(tables, at, &quick).ok()?;
        if done.converged {
            return Some(done.energy);
        }
        steps += done.iterations;
        if done.iterations == STRETCH {
            continue;
        }
        // Its line search found no way on, as happens where UFF's energy has a step (its van der
        // Waals terms are cut off). The usual minimiser mostly gets past that; to leave the rest
        // to it as well took thousands of steps.
        let mut flat_there = false;
        let past = optim::minimize_with(tables, at, &usual, false, &mut |i: &IterationInfo<'_>| {
            flat_there = i.grad.iter().all(|g| g.abs() <= flat);
            if flat_there {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        });
        if flat_there {
            return Some(past.energy);
        }
        // Neither moves it.
        if done.iterations + past.iterations <= 2 {
            return None;
        }
        steps += past.iterations;
    }
    None
}

/// `minimize_with` of `field` by `options`, from close to a minimum, nearly all of the way with the
/// quick minimiser where `tables` of the same force field are given: then the last digits depend on
/// the number of threads of the pool this is called in.
pub(super) fn to_the_end(
    field: &dyn Field,
    tables: Option<&FastForceField>,
    at: &mut [f64],
    options: &MinimizeOptions,
    stop: &AtomicBool,
) -> MinimizeResult {
    if let Some(tables) = tables {
        fall(tables, at, NEAR, stop);
    }
    optim::minimize_with(field, at, options, false, &mut super::shared::until(stop))
}

impl Field for Downhill {
    fn num_points(&self) -> usize {
        self.tables.num_points()
    }

    fn energy(&self, pos: &[f64]) -> f64 {
        self.energy_grad(pos, &mut vec![0.0; pos.len()])
    }

    fn energy_grad(&self, pos: &[f64], grad: &mut [f64]) -> f64 {
        let energy = self.tables.energy_grad(pos, grad);
        if !energy.is_finite() {
            return energy;
        }
        if grad.iter().all(|g| g.abs() <= self.flat) {
            grad.fill(0.0);
            return energy;
        }
        if !self.stop.load(Ordering::Relaxed)
            && let Some(fall) = self.below(pos)
        {
            let mut square = 0.0;
            for ((g, x), to) in grad.iter_mut().zip(pos).zip(&*fall.to) {
                *g = x - to;
                square += *g * *g;
            }
            return fall.energy + 0.5 * square;
        }
        grad.fill(0.0);
        // Stopped: where it is counts as its end, and is looked at again (see `relaxed`).
        if self.stop.load(Ordering::Relaxed) {
            energy
        } else {
            f64::NAN
        }
    }

    fn gradient(&self, pos: &[f64], grad: &mut [f64]) {
        self.energy_grad(pos, grad);
    }

    fn warnings(&self) -> &[ff::Warning] {
        self.tables.warnings()
    }
}

/// Hands out the one force field, whatever the molecule: setting it up takes longer than a hop.
pub(super) struct Ready(pub Arc<Downhill>);

impl ForceFieldBuilder for Ready {
    fn name(&self) -> &str {
        "downhill"
    }

    fn build(
        &self,
        _: &Molecule,
        _: &[ff::Constraint],
    ) -> molecule_optimizer_rs::Result<ContribForceField> {
        Err(MoError::ForceField("only a trait object".into()))
    }

    fn build_dyn(
        &self,
        _: &Molecule,
        _: &[ff::Constraint],
    ) -> molecule_optimizer_rs::Result<Box<dyn Field>> {
        Ok(Box::new(Shared(self.0.clone())))
    }
}

struct Shared(Arc<Downhill>);

impl Field for Shared {
    fn num_points(&self) -> usize {
        self.0.num_points()
    }

    fn energy(&self, pos: &[f64]) -> f64 {
        self.0.energy(pos)
    }

    fn energy_grad(&self, pos: &[f64], grad: &mut [f64]) -> f64 {
        self.0.energy_grad(pos, grad)
    }

    fn warnings(&self) -> &[ff::Warning] {
        self.0.warnings()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::three_d::{self, ForceField, Solvation};
    use molecule_optimizer_rs::calc::{BasinHoppingOptions, HoppingStart, SharedBuilder};
    use molecule_optimizer_rs::fast::{FastBuilder, FastOptions};
    use molecule_optimizer_rs::tasks::EngineConfig;

    /// Molecules of butanol in a row.
    fn cluster(count: usize) -> Molecule {
        let one = three_d::generate(
            &crate::mechanism::testkit::molecule("CCCCO"),
            &chembuider_rs::Config::default(),
            ForceField::Mmff94,
            Solvation::default(),
        )
        .unwrap();
        let one = three_d::read_molfile(&one.molfile).unwrap();
        let mut all = one.clone();
        for k in 1..count {
            for (atom, p) in one.atoms().iter().zip(&one.coords) {
                all.add_atom(atom.clone(), [p[0], p[1] + 5.0 * k as f64, p[2]]);
            }
            let first = k * one.num_atoms();
            for bond in one.bonds() {
                all.add_bond(bond.begin + first, bond.end + first, bond.order);
            }
        }
        all
    }

    fn flat(coords: &[[f64; 3]]) -> Vec<f64> {
        coords.iter().flatten().copied().collect()
    }

    fn field(mol: &Molecule, force_field: ForceField, stop: bool) -> Arc<Downhill> {
        let n = mol.num_atoms();
        let builder: SharedBuilder =
            three_d::restrained_builder(force_field, Solvation::default(), &[], &[], n);
        let fast = FastBuilder::new(builder, FastOptions::exact());
        let tables = Arc::new(fast.build_fast(mol, &[]).unwrap());
        let stop = Arc::new(AtomicBool::new(stop));
        let start = flat(&mol.coords);
        Arc::new(Downhill::new(tables, &start, 0.05, &Arc::default(), stop).unwrap())
    }

    /// The library's search under it finds minima of the real force field, the same whatever
    /// the number of threads.
    #[test]
    fn hops_end_at_real_minima() {
        let mol = cluster(4);
        for force_field in [ForceField::Mmff94, ForceField::Uff] {
            let mut options = BasinHoppingOptions {
                num_chains: 6,
                num_hops: 5,
                start: HoppingStart::Input,
                hop_grad_tol: TOLERANCE,
                ..BasinHoppingOptions::default()
            };
            options.minimize.max_iters = 0;
            let on = |threads| {
                let field = field(&mol, force_field, false);
                let engine = Engine::new(EngineConfig {
                    num_threads: Some(threads),
                    ..EngineConfig::default()
                });
                let ready = Arc::new(Ready(field.clone()));
                let job =
                    engine
                        .unwrap()
                        .basin_hopping(Arc::new(mol.clone()), ready, options.clone());
                (job.wait_blocking().unwrap(), field)
            };
            let (found, field) = on(1);
            assert_eq!((found.hops, found.rejected_failed), (30, 0));
            assert!(found.minima.len() > 1);
            for m in &found.minima {
                let at = flat(&m.coords);
                let mut slope = vec![0.0; at.len()];
                let energy = field.tables.energy_grad(&at, &mut slope);
                assert!((energy - m.energy).abs() < 1.0e-9);
                assert!(slope.iter().all(|g| g.abs() <= 0.05));
            }
            assert_eq!(on(5).0.minima, found.minima);
        }
    }

    /// It would end the app where a pool's own thread panics.
    #[test]
    fn a_panic_beside_the_calling_thread_is_that_threads() {
        let bad = || catch_unwind(|| alone(|| -> usize { panic!("bad hop") }));
        let why = bad().unwrap_err();
        assert_eq!(why.downcast_ref::<&str>(), Some(&"bad hop"));
        // The thread is still there for the next.
        assert!(bad().is_err());
        assert_eq!(alone(|| 7), 7);
        // In one of the library's searches it is the search's error.
        let one = Engine::new(EngineConfig {
            num_threads: Some(2),
            ..EngineConfig::default()
        });
        let job = one
            .unwrap()
            .spawn((), 0, |_| Ok(alone(|| -> usize { panic!("bad hop") })));
        let error = job.wait_blocking().unwrap_err().to_string();
        assert!(error.contains("bad hop"), "{error}");
    }

    /// Away from a minimum it leads to the one below, and stopped nowhere.
    #[test]
    fn it_slopes_towards_the_minimum_until_it_is_stopped() {
        let mol = cluster(2);
        let away: Vec<f64> = (flat(&mol.coords).iter().enumerate())
            .map(|(i, x)| x + 0.1 * (i as f64).sin())
            .collect();
        let going = field(&mol, ForceField::Mmff94, false);
        let mut slope = vec![0.0; away.len()];
        let energy = going.energy_grad(&away, &mut slope);
        let below: Vec<f64> = away.iter().zip(&slope).map(|(x, g)| x - g).collect();
        let low = going.energy_grad(&below, &mut slope);
        assert!(low < energy && low < going.tables.energy(&away));
        assert_eq!(low, going.tables.energy(&below));
        assert!(slope.iter().all(|&g| g == 0.0));
        // Close to it as well: it may be a hair's breadth away and still not be reached.
        let near: Vec<f64> = (below.iter().enumerate())
            .map(|(i, x)| x + 1.0e-3 * (i as f64).cos())
            .collect();
        going.energy_grad(&near, &mut slope);
        assert!(slope.iter().any(|g| g.abs() > TOLERANCE));
        let stopped = field(&mol, ForceField::Mmff94, true);
        let energy = stopped.energy_grad(&away, &mut slope);
        assert_eq!(energy, stopped.tables.energy(&away));
        assert!(slope.iter().all(|&g| g == 0.0));
    }
}
