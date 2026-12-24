use chembuider_rs::BondOrder;
use chembuider_rs::molecule::{CurlyArrow, CurlyEnd};

use super::testkit::drawn;
use super::*;

/// The steps found for `reaction`, each as the elements its electrons go along; `:` for a step
/// that starts with a lone pair.
fn steps(reaction: &str) -> Vec<String> {
    let (mol, arrow) = drawn(reaction);
    let s = solve(&mol, arrow).unwrap_or_else(|e| panic!("{reaction}: {e:?}"));
    s.route
        .steps
        .iter()
        .map(|step| {
            let names: Vec<&str> = step
                .path
                .iter()
                .map(|&i| s.reactants.nodes[i].symbol.as_str())
                .collect();
            format!(
                "{}{}",
                if step.from_pair { ":" } else { "" },
                names.join(" ")
            )
        })
        .collect()
}

fn refused(reaction: &str) -> Refusal {
    let (mol, arrow) = drawn(reaction);
    propose(&mol, arrow).expect_err(reaction)
}

/// Move the electrons `arrow` moves, as a reader of the drawing would.
fn push(mol: &mut Molecule, arrow: &CurlyArrow) {
    fn change(mol: &mut Molecule, a: u32, b: u32, by: i16) {
        let now = mol.bond_between(a, b).map(|b| (b.id, b.valence()));
        let order = now.map_or(0, |n| n.1) + by;
        if let Some((id, _)) = now {
            mol.remove_bond(id);
        }
        let order = match order {
            0 => return,
            1 => BondOrder::Single,
            2 => BondOrder::Double,
            3 => BondOrder::Triple,
            _ => panic!("a bond of order {order}"),
        };
        mol.add_bond(a, b, order);
    }
    let (giver, by_way) = match arrow.from {
        CurlyEnd::Atom(a) => (a, a),
        CurlyEnd::Bond { bond, onto } => {
            let b = mol.bond_by_id(bond).unwrap();
            let other = if b.begin == onto { b.end } else { b.begin };
            change(mol, other, onto, -1);
            (other, onto)
        }
        other => panic!("{other:?}"),
    };
    let taker = match arrow.to {
        CurlyEnd::Atom(a) => a,
        CurlyEnd::Bond { bond, .. } => {
            let b = mol.bond_by_id(bond).unwrap();
            assert!(b.begin == by_way || b.end == by_way);
            if b.begin == by_way { b.end } else { b.begin }
        }
        other => panic!("{other:?}"),
    };
    if taker != by_way {
        change(mol, by_way, taker, 1);
    }
    mol.atom_by_id_mut(giver).unwrap().charge += 1;
    mol.atom_by_id_mut(taker).unwrap().charge -= 1;
}

/// The structures `atoms` with every hydrogen an atom, so that moving electrons moves nothing
/// that is only implied.
fn explicit(mol: &Molecule, structures: &[Vec<u32>]) -> Molecule {
    let atoms: Vec<u32> = structures.iter().flatten().copied().collect();
    let mut out = mol.substructure(&atoms);
    let species = Species::read(mol, &atoms).unwrap();
    for h in species.heavy..species.nodes.len() {
        if species.nodes[h].id.is_none() {
            let on = species.nodes[species.neighbors[h][0]].id.unwrap();
            let id = out.add_atom("H".into(), [0.0, 0.0], 0);
            out.add_bond(on, id, BondOrder::Single);
        }
    }
    out
}

fn species(mol: &Molecule) -> Species {
    let all: Vec<u32> = mol.atoms.iter().map(|a| a.id).collect();
    Species::read(mol, &all).unwrap()
}

fn total_charge(s: &Species) -> i32 {
    s.nodes.iter().map(|n| i32::from(n.charge)).sum()
}

/// Every step drawn for `reaction` leads, by its curly arrows, to the structures drawn next, and
/// no atom of the second row is over its octet.
fn check_drawing(reaction: &str) {
    let (mol, arrow) = drawn(reaction);
    let proposal = propose(&mol, arrow).unwrap_or_else(|e| panic!("{reaction}: {e:?}"));
    let mut after = mol.clone();
    let added = proposal.apply(&mut after);
    assert!(!added.is_empty(), "{reaction}");
    assert_eq!(
        propose(&after, arrow).err(),
        Some(Refusal::AlreadyDrawn),
        "{reaction}"
    );

    // Each drawing on its own line, so that the arrows' sides are read whatever the line breaks.
    let Some(row) = proposal.row() else {
        // On the reactants: what is left of the products is what they lead to.
        let sides = after.reaction_sides(after.object_by_id(arrow).unwrap().as_arrow());
        let mut there = explicit(&after, &sides.reactants);
        let charge = total_charge(&species(&there));
        for c in after.curly_arrows() {
            push(&mut there, c);
        }
        let there = species(&there);
        assert_eq!(total_charge(&there), charge, "{reaction}");
        for p in &sides.products {
            let p = mapping::signature(&Species::read(&after, p).unwrap());
            assert!(
                there.components().iter().any(|c| {
                    let ids: Vec<u32> = c.iter().filter_map(|&i| there.nodes[i].id).collect();
                    mapping::signature(&species(&part(&there, &ids))) == p
                }),
                "{reaction}: a product is not reached"
            );
        }
        return;
    };
    for a in row.objects.iter().filter_map(|o| o.as_arrow()) {
        let sides = row.reaction_sides(Some(a));
        if sides.reactants.is_empty() || sides.products.is_empty() {
            continue;
        }
        let mut here = explicit(row, &sides.reactants);
        let charge = total_charge(&species(&here));
        let ids: Vec<u32> = sides.reactants.iter().flatten().copied().collect();
        for c in row.curly_arrows() {
            if c.atoms(row).iter().all(|a| ids.contains(a)) {
                push(&mut here, c);
            }
        }
        let (here, next) = (species(&here), {
            let atoms: Vec<u32> = sides.products.iter().flatten().copied().collect();
            Species::read(row, &atoms).unwrap()
        });
        assert_eq!(total_charge(&here), charge, "{reaction}");
        assert_eq!(
            mapping::signature(&here),
            mapping::signature(&next),
            "{reaction}: the arrows lead elsewhere"
        );
    }
    for a in &row.atoms {
        assert!(
            !chembuider_rs::molecule::depict::is_valence_invalid(row, a.id),
            "{reaction}: {} has too many bonds",
            a.element
        );
    }
}

/// The atoms `ids` of `s` as a drawing.
fn part(s: &Species, ids: &[u32]) -> Molecule {
    let mut m = Molecule::default();
    let mut new = std::collections::HashMap::new();
    for (i, n) in s.nodes.iter().enumerate() {
        if n.id.is_some_and(|id| ids.contains(&id)) {
            new.insert(i, m.add_atom(n.symbol.clone(), n.pos, n.charge));
        }
    }
    for (&(a, b), &o) in &s.bonds {
        if let (Some(&a), Some(&b)) = (new.get(&a), new.get(&b)) {
            let order = match o {
                1 => BondOrder::Single,
                2 => BondOrder::Double,
                _ => BondOrder::Triple,
            };
            m.add_bond(a, b, order);
        }
    }
    m
}

#[test]
fn one_step_reactions() {
    for (reaction, step) in [
        ("[OH-].CBr>>CO.[Br-]", ":O C Br"),
        ("[Na+].[OH-].CCBr>>CCO", ":O C Br"),
        ("[C-]#N.CC(=O)C>>CC([O-])(C)C#N", ":C C O"),
        ("CC(=O)[O-].[NH4+]>>CC(=O)O.N", ":O H N"),
        ("CC[O-].CC(C)Br>>CC=C.[Br-].CCO", ":O H C C Br"),
        ("C[O-].C=CC(C)=O>>COCC=C(C)[O-]", ":O C C C O"),
        ("C1CO1.C[O-]>>COCC[O-]", ":O C O"),
        ("CI.CC(=O)[CH-]C(C)=O>>CC(=O)C(C)C(C)=O.[I-]", ":C C I"),
        ("C=CC=C.C=C>>C1CCC=CC1", "C C C C C C C"),
    ] {
        assert_eq!(steps(reaction), [step], "{reaction}");
        check_drawing(reaction);
    }
}

#[test]
fn a_claisen_rearrangement_goes_round_six_atoms() {
    let found = steps("C=CCOC=C>>C=CCCC=O");
    assert_eq!(found.len(), 1);
    assert!(found[0].split(' ').count() == 7 && found[0].contains('O'));
    check_drawing("C=CCOC=C>>C=CCCC=O");
}

#[test]
fn reactions_of_several_steps() {
    for (reaction, expected) in [
        // Addition, collapse, and the acid's proton to the methoxide.
        (
            "[OH-].CC(=O)OC>>CC(=O)[O-].CO",
            vec![":O C O", ":O C O", ":O H O"],
        ),
        // A proton of the work-up, which is not drawn.
        ("[C-]#N.CC(=O)C>>CC(O)(C)C#N", vec![":C C O", ":O H"]),
        (
            "CC(C)(C)Br.O>>CC(C)(C)O.Br",
            vec!["C Br", ":O C", ":Br H O"],
        ),
        ("CC=C.Br>>CC(Br)C", vec!["C C H Br", ":Br C"]),
        ("C=C.BrBr>>BrCCBr", vec![":Br C C Br Br", ":Br C Br"]),
        (
            "CC(=O)Cl.CN>>CC(=O)NC",
            vec![":N C O", ":O C Cl", ":Cl H N"],
        ),
        ("CC(=O)C.[BH4-]>>CC(O)C", vec!["B H C O", ":O H"]),
        (
            "C1=CC=CC=C1.[N+](=O)=O>>C1=CC=CC=C1[N+](=O)[O-]",
            vec!["C C N O", "H C C"],
        ),
        (
            "CC=O.CC=O.[OH-]>>CC(O)CC=O",
            vec![":O H C C O", ":O C C C O", ":O H O"],
        ),
    ] {
        assert_eq!(steps(reaction), expected, "{reaction}");
        check_drawing(reaction);
    }
}

#[test]
fn a_fischer_esterification_goes_through_its_tetrahedral_intermediates() {
    let reaction = "CC(=O)O.CO.[H+]>>CC(=O)OC.O";
    let found = steps(reaction);
    assert_eq!(
        found[1..],
        [":O C O", ":O H O", ":O C O", "H O"],
        "{found:?}"
    );
    assert!(found[0].ends_with("O H"), "{found:?}");
    check_drawing(reaction);
}

#[test]
fn an_acid_makes_an_acetal() {
    let reaction = "CC=O.CO.CO.[H+]>>CC(OC)OC.O";
    assert_eq!(
        steps(reaction),
        [":O H", ":O C O", ":O H O", ":O C O", ":O C O", "H O"]
    );
    check_drawing(reaction);
}

#[test]
fn a_pinacol_rearrangement_moves_a_methyl() {
    let reaction = "CC(C)(O)C(C)(C)O.[H+]>>CC(=O)C(C)(C)C";
    assert_eq!(steps(reaction), [":O H", "C O", ":O C C C", ":O H O"]);
    check_drawing(reaction);
}

#[test]
fn what_cannot_be_followed_is_refused() {
    let benzene = "C1=CC=CC=C1>>C1=CC=CC=C1";
    assert_eq!(refused(benzene), Refusal::NothingChanges);
    // The same ring with its double bonds the other way round.
    assert_eq!(
        refused("CC1=CC=CC=C1>>CC=1C=CC=CC1"),
        Refusal::NothingChanges
    );
    assert_eq!(refused("CBr>>CO"), Refusal::AtomsMissing);
    assert_eq!(refused("CC>>CCC"), Refusal::AtomsMissing);
    assert_eq!(refused("CC(C)=O.C[Mg]Br>>CC(C)(C)O"), Refusal::Unsupported);
    assert_eq!(refused(">>CC"), Refusal::NoReaction);
    assert_eq!(refused("CC>>"), Refusal::NoReaction);
    // Nothing makes an alkane of an alkene here.
    assert_eq!(refused("C=C>>CC"), Refusal::NotFound);
}

/// Sixty atoms, with aromatic rings and alike groups: no trouble to map or to search.
#[test]
fn a_large_substrate_is_followed() {
    let reaction = "CC(C)(C)C1=CC(C(C)(C)C)=CC(C(C)(C)C)=C1C(=O)Cl.\
                    NC2=CC=C(C3=CC=C(C4=CC=CC=C4)C=C3)C=C2>>\
                    CC(C)(C)C1=CC(C(C)(C)C)=CC(C(C)(C)C)=C1C(=O)\
                    NC2=CC=C(C3=CC=C(C4=CC=CC=C4)C=C3)C=C2";
    assert_eq!(steps(reaction), [":N C O", ":O C Cl", ":Cl H N"]);
}

/// Structures that share little: given up in bounded time.
#[test]
fn unrelated_structures_are_given_up() {
    assert_eq!(
        refused("C1=CC=CC=C1C(=O)CCCCCCCC>>CCCCCCOCCCC"),
        Refusal::NotFound
    );
}

/// The arrows on the reactants, end by end, and a hydrogen of a label drawn out for them.
#[test]
fn an_elimination_is_drawn_on_the_reactants() {
    let (mut mol, arrow) = drawn("CC[O-].CC(C)Br>>CC=C.[Br-].CCO");
    let atoms = mol.atoms.len();
    let proposal = propose(&mol, arrow).unwrap();
    assert!(proposal.row().is_none());
    assert_eq!((proposal.arrow, proposal.steps), (arrow, 1));
    let added = proposal.apply(&mut mol);
    assert_eq!(added.len(), 3);
    assert_eq!(mol.atoms.len(), atoms + 1, "the hydrogen that is taken");
    let said: Vec<String> = mol
        .curly_arrows()
        .map(|c| chembuider_rs::molecule::curly::describe(&mol, c))
        .collect();
    assert_eq!(said.len(), 3);
    for c in mol.curly_arrows() {
        assert!(chembuider_rs::molecule::curly::geometry(&mol, c).is_some());
    }
}
