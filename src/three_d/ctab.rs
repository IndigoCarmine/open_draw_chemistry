//! The one writer of MDL connection tables (molfiles): the drawing's ([`super::molfile`]) and
//! the models' and assemblies' ([`super::convert`]) are both written here, so what one can say
//! the other can.
//!
//! V2000 when the counts fit its three digits, V3000 otherwise.

use std::fmt::Write as _;

/// The most atoms, and bonds, a V2000 counts line can say.
pub(crate) const V2000_MAX: usize = 999;

pub(crate) struct Atom<'a> {
    pub symbol: &'a str,
    pub pos: [f64; 3],
    pub charge: i8,
    /// The mass number, or 0 for the natural mix.
    pub isotope: u16,
    /// Unpaired electrons.
    pub radicals: u8,
}

pub(crate) struct Bond {
    /// Atom indices, from 0.
    pub begin: usize,
    pub end: usize,
    /// The molfile's bond type: 1–3 the order, 4 aromatic, 9 dative (from `begin`), 0 none.
    pub kind: u8,
    /// V2000's stereo flag: 1 a solid wedge, 6 a hashed one, 4 a wavy bond, 3 a crossed double.
    pub stereo: u8,
}

pub(crate) struct Table<'a> {
    pub name: &'a str,
    /// Drawn in the plane, not placed in space.
    pub flat: bool,
    /// The wedges mean the enantiomer drawn, not either one.
    pub chiral: bool,
    pub atoms: Vec<Atom<'a>>,
    pub bonds: Vec<Bond>,
}

/// The molfile's code of so many unpaired electrons: 2 a doublet, 3 a triplet.
fn radical_code(electrons: u8) -> u8 {
    match electrons {
        0 => 0,
        1 => 2,
        _ => 3,
    }
}

impl Table<'_> {
    pub fn write(&self) -> String {
        let mut out = String::with_capacity(80 * (self.atoms.len() + self.bonds.len()) + 200);
        let _ = writeln!(out, "{}", self.name.lines().next().unwrap_or(""));
        let _ = writeln!(
            out,
            "  OpenDraw          {}D",
            if self.flat { 2 } else { 3 }
        );
        let _ = writeln!(out);
        if self.atoms.len() <= V2000_MAX && self.bonds.len() <= V2000_MAX {
            self.write_v2000(&mut out);
        } else {
            self.write_v3000(&mut out);
        }
        let _ = writeln!(out, "M  END");
        out
    }

    fn write_v2000(&self, out: &mut String) {
        let _ = writeln!(
            out,
            "{:>3}{:>3}  0  0{:>3}  0  0  0  0  0999 V2000",
            self.atoms.len(),
            self.bonds.len(),
            u8::from(self.chiral)
        );
        for a in &self.atoms {
            let [x, y, z] = a.pos;
            // Charges go in `M  CHG` below, which supersedes the atom line's field.
            let _ = writeln!(
                out,
                "{x:>10.4}{y:>10.4}{z:>10.4} {:<3} 0  0  0  0  0  0  0  0  0  0  0  0",
                a.symbol
            );
        }
        for b in &self.bonds {
            let _ = writeln!(
                out,
                "{:>3}{:>3}{:>3}{:>3}  0  0  0",
                b.begin + 1,
                b.end + 1,
                b.kind,
                b.stereo
            );
        }
        self.write_property(out, "CHG", |a| i32::from(a.charge));
        self.write_property(out, "ISO", |a| i32::from(a.isotope));
        self.write_property(out, "RAD", |a| i32::from(radical_code(a.radicals)));
    }

    /// The V2000 property lines `M  <name>` giving each atom (by number) its value where that
    /// is not 0, at most eight a line.
    fn write_property(&self, out: &mut String, name: &str, value: impl Fn(&Atom) -> i32) {
        let values: Vec<(usize, i32)> = (1..)
            .zip(self.atoms.iter().map(value))
            .filter(|&(_, v)| v != 0)
            .collect();
        for chunk in values.chunks(8) {
            let _ = write!(out, "M  {name}{:>3}", chunk.len());
            for (atom, value) in chunk {
                let _ = write!(out, " {atom:>3} {value:>3}");
            }
            let _ = writeln!(out);
        }
    }

    fn write_v3000(&self, out: &mut String) {
        let _ = writeln!(out, "  0  0  0     0  0            999 V3000");
        let _ = writeln!(out, "M  V30 BEGIN CTAB");
        let _ = writeln!(
            out,
            "M  V30 COUNTS {} {} 0 0 {}",
            self.atoms.len(),
            self.bonds.len(),
            u8::from(self.chiral)
        );
        let _ = writeln!(out, "M  V30 BEGIN ATOM");
        for (a, number) in self.atoms.iter().zip(1..) {
            let [x, y, z] = a.pos;
            let _ = write!(out, "M  V30 {number} {} {x:.4} {y:.4} {z:.4} 0", a.symbol);
            for (key, value) in [
                ("CHG", i32::from(a.charge)),
                ("MASS", i32::from(a.isotope)),
                ("RAD", i32::from(radical_code(a.radicals))),
            ] {
                if value != 0 {
                    let _ = write!(out, " {key}={value}");
                }
            }
            let _ = writeln!(out);
        }
        let _ = writeln!(out, "M  V30 END ATOM");
        let _ = writeln!(out, "M  V30 BEGIN BOND");
        for (b, number) in self.bonds.iter().zip(1..) {
            let (begin, end) = (b.begin + 1, b.end + 1);
            let _ = write!(out, "M  V30 {number} {} {begin} {end}", b.kind);
            // V3000 says a wedge, a hash and "either" as CFG 1, 3 and 2.
            match b.stereo {
                1 => out.push_str(" CFG=1"),
                6 => out.push_str(" CFG=3"),
                3 | 4 => out.push_str(" CFG=2"),
                _ => {}
            }
            let _ = writeln!(out);
        }
        let _ = writeln!(out, "M  V30 END BOND");
        let _ = writeln!(out, "M  V30 END CTAB");
    }
}
