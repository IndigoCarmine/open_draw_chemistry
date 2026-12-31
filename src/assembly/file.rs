//! Saving and opening an assembly (`.odasm`): JSON holding the monomers, the steps and the
//! hand-placed molecules, so opening the file builds exactly the same assembly.

use std::fmt;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::model::{Design, MAX_REPEATS, MAX_STEP_COPIES, Step};

/// The file extension.
pub const EXTENSION: &str = "odasm";

/// The newest version read; files of a newer version are refused.
///
/// 2 added the crystal step (`Lattice`, with its operations as `x,y,z` text). Version 1 files
/// read unchanged; an older app opening a version 2 file says it is newer instead of calling
/// it damaged. 3 added the move/rotate step (`Transform`) the same way, and 4 the arc step
/// (`Bend`).
///
/// A monomer's segments and its link to the document's 3D model
/// ([`super::Component::segments`], [`super::Component::from_document_model`]) need no version:
/// they are written only when a monomer has them, an older app ignores them (fields it does
/// not know are skipped), and a file without them reads as none. They are read leniently: a
/// segment's colour rule or style it does not know as following the view, a segment it cannot
/// read (of a later version's shape) left out, segments it cannot read at all as none (see
/// [`crate::three_d::Segments::from_json`]), so a later version's segments never keep the file
/// from opening.
///
/// A design's enums are read strictly: a step, a pivot or a bend's orientation this version
/// does not have cannot stand in for one it does without building another assembly. So a new
/// variant of any of them ([`Step`], [`super::model::Pivot`], [`super::model::BendOrient`])
/// needs a new version here, and [`version_for`] to give it only to the designs that use it,
/// so that an older app says the file is newer rather than damaged (see
/// [`crate::serde_compat`] for the values that are read leniently instead).
pub const VERSION: u32 = 4;

/// The version a file of `design` needs: the oldest one that holds every step it uses, so
/// an assembly without a move/rotate step still opens in a release that reads only version 2.
fn version_for(design: &Design) -> u32 {
    let has = |f: fn(&Step) -> bool| design.steps.iter().any(f);
    if has(|step| matches!(step, Step::Bend(_))) {
        4
    } else if has(|step| matches!(step, Step::Transform(_))) {
        3
    } else {
        2
    }
}

#[derive(Serialize, Deserialize)]
struct FileContents {
    version: u32,
    #[serde(flatten)]
    design: Design,
}

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    /// Not an assembly file, or a damaged one.
    Invalid(String),
    /// Written by a newer version of the app.
    Newer(u32),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Invalid(e) => f.write_str(&t!("assembly.error.file_invalid", detail = e)),
            Error::Newer(v) => f.write_str(&t!(
                "assembly.error.file_newer",
                version = v,
                supported = VERSION
            )),
        }
    }
}

impl std::error::Error for Error {}

/// `design` as the text of an `.odasm` file.
pub fn to_string(design: &Design) -> String {
    let contents = FileContents {
        version: version_for(design),
        design: design.clone(),
    };
    serde_json::to_string_pretty(&contents).expect("a design always serialises")
}

/// The design in the text of an `.odasm` file.
pub fn from_str(text: &str) -> Result<Design, Error> {
    #[derive(Deserialize)]
    struct Version {
        version: Option<u32>,
    }
    let version: Version = serde_json::from_str(text).map_err(|e| Error::Invalid(e.to_string()))?;
    match version.version {
        Some(v) if v > VERSION => return Err(Error::Newer(v)),
        Some(_) => {}
        None => {
            return Err(Error::Invalid(
                t!("assembly.error.file_no_version").to_owned(),
            ));
        }
    }
    let contents: FileContents =
        serde_json::from_str(text).map_err(|e| Error::Invalid(e.to_string()))?;
    let mut design = contents.design;
    check_counts(&design)?;
    // The build looks excluded copies up by binary search and counts them once each.
    design.excluded.sort_unstable();
    design.excluded.dedup();
    // Segments that do not fit their monomer's atoms (a damaged file) are left out, and only
    // the last monomer taken from the document's model follows it.
    for c in &mut design.components {
        c.segments = std::mem::take(&mut c.segments).normalized(c.atoms.len());
    }
    let linked = design
        .components
        .iter()
        .rposition(|c| c.from_document_model);
    for (i, c) in design.components.iter_mut().enumerate() {
        c.from_document_model = Some(i) == linked;
    }
    Ok(design)
}

/// Refuse a design that no copy of the app saves: a step asking for more copies, or a crystal
/// for more repeats, than its field goes up to. Such a file is damaged or made by hand, and
/// opening it would only lead to a build too large to make; refused here, it says so as a
/// damaged file does. (Steps within their limits can still multiply past what can be built:
/// that design opens, and the build says it is too large, so it can be made smaller.)
fn check_counts(design: &Design) -> Result<(), Error> {
    for (k, step) in design.steps.iter().enumerate() {
        let (count, max) = match step {
            Step::Ring(s) => (s.n, MAX_STEP_COPIES),
            Step::Stack(s) => (s.n, MAX_STEP_COPIES),
            Step::Array(s) => (s.n, MAX_STEP_COPIES),
            Step::Lattice(l) => (l.reps.into_iter().max().unwrap_or(1), MAX_REPEATS),
            Step::Transform(_) | Step::Bend(_) => continue,
        };
        if count > max {
            return Err(Error::Invalid(t!(
                "assembly.error.file_too_many",
                index = k + 1,
                step = step.label(),
                count = count,
                max = max
            )));
        }
    }
    Ok(())
}

/// Write `design` to `path`, replacing the file whole or not at all (see
/// [`crate::fs_util::write_atomically`]).
pub fn save(path: &Path, design: &Design) -> Result<(), Error> {
    crate::fs_util::write_atomically(path, to_string(design).as_bytes()).map_err(Error::Io)
}

pub fn open(path: &Path) -> Result<Design, Error> {
    let text = std::fs::read_to_string(path).map_err(Error::Io)?;
    from_str(&text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assembly::build::build;
    use crate::assembly::math::Rigid;
    use crate::assembly::model::{Component, Instance, Step};
    use crate::three_d::{Atom3d, Bond3d};

    #[test]
    fn a_saved_assembly_opens_to_the_same_build() {
        let atom = |e: &str, pos| Atom3d {
            element: e.into(),
            pos,
            ..Default::default()
        };
        let mut stack = Step::new_stack();
        if let Step::Stack(s) = &mut stack {
            s.twist_deg = 12.5;
            s.slip = 0.7;
        }
        let mut off = Step::new_array();
        *off.enabled_mut() = false;
        let design = Design {
            components: vec![Component {
                name: "urea 尿素".into(),
                atoms: vec![
                    atom("C", [0.1, 0.2, 0.3]),
                    atom("O", [1.33, 0.2, 0.3]),
                    atom("N", [-0.6, 1.4, 0.3]),
                ],
                bonds: vec![Bond3d {
                    begin: 0,
                    end: 1,
                    order: 2,
                    ..Default::default()
                }],
                orient: Some([0, 1, 2]),
                ..Default::default()
            }],
            base: 0,
            steps: vec![Step::new_ring(), stack, off],
            manual: vec![Instance {
                component: 0,
                transform: Rigid::translation([1.0, 2.0, 3.0]),
            }],
            excluded: vec![3],
            ..Default::default()
        };
        let text = to_string(&design);
        assert!(text.contains("\"version\": 2"));
        let back = from_str(&text).unwrap();
        assert_eq!(back, design);
        assert_eq!(build(&back, 1).unwrap(), build(&design, 1).unwrap());

        let dir = std::env::temp_dir().join(format!("odasm-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.odasm");
        save(&path, &design).unwrap();
        assert_eq!(open(&path).unwrap(), design);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The ids that keep picks on their molecules ([`crate::assembly::model::Ids`]) are saved
    /// once something has been removed, and a file without them — an older one — opens with
    /// the molecules named by their places.
    #[test]
    fn ids_are_saved_and_older_files_open_without_them() {
        use crate::assembly::model::Origin;
        let atom = Atom3d {
            element: "C".into(),
            pos: [0.0; 3],
            ..Default::default()
        };
        let component = Component {
            name: "c".into(),
            atoms: vec![atom],
            bonds: Vec::new(),
            orient: None,
            ..Default::default()
        };
        let placed = |x| Instance {
            component: 0,
            transform: Rigid::translation([x, 0.0, 0.0]),
        };
        let old = r#"{"version": 2, "components": [{"name": "c", "atoms": [{"element": "C", "pos": [0, 0, 0]}], "bonds": []}], "manual": [{"component": 0, "transform": {"rot": [[1, 0, 0], [0, 1, 0], [0, 0, 1]], "trans": [5, 0, 0]}}]}"#;
        let design = from_str(old).unwrap();
        assert_eq!(design.manual.len(), 1);
        assert_eq!(design.molecule_of(Origin::Manual(0)), Some(1));
        // Nothing removed yet: nothing more is written than before.
        assert!(!to_string(&design).contains("ids"));

        let mut design = Design {
            components: vec![component],
            manual: vec![placed(1.0), placed(2.0), placed(3.0)],
            ..Default::default()
        };
        let third = design.origin_of(3).unwrap();
        assert!(design.remove_molecule(1));
        let back = from_str(&to_string(&design)).unwrap();
        assert_eq!(back, design);
        assert_eq!(back.molecule_of(third), Some(2));
    }

    /// A monomer's segments and its link to the document's model are saved and read back; a
    /// design without them is written as before (no new keys, the same version), and a file
    /// of an earlier version, without them, opens with none. Segments that do not fit their
    /// monomer are left out, and only the last linked monomer stays linked.
    #[test]
    fn segments_and_the_model_link_are_saved_and_older_files_open_without_them() {
        use crate::three_d::Segments;
        use crate::three_d::segments::{SegmentColor, SegmentStyle};
        let atom = |e: &str, x| Atom3d {
            element: e.into(),
            pos: [x, 0.0, 0.0],
            ..Default::default()
        };
        let plain = Component {
            name: "c".into(),
            atoms: vec![atom("C", 0.0), atom("O", 1.2), atom("H", 2.0)],
            ..Default::default()
        };
        let design = Design {
            components: vec![plain.clone()],
            steps: vec![Step::new_ring()],
            ..Default::default()
        };
        let text = to_string(&design);
        assert!(!text.contains("segments") && !text.contains("from_document_model"));
        assert!(text.contains("\"version\": 2"));

        let (mut segments, id) = Segments::default().with_new(&[1, 2], 3).unwrap();
        let segment = segments.segment_mut(id).unwrap();
        segment.name = "OH".into();
        segment.color = SegmentColor::Uniform;
        segment.style = SegmentStyle::Spheres;
        segment.opacity = 0.5;
        segment.visible = false;
        let mut with = design.clone();
        with.components[0].segments = segments;
        with.components[0].from_document_model = true;
        let text = to_string(&with);
        assert!(text.contains("\"version\": 2"), "no new version");
        let back = from_str(&text).unwrap();
        assert_eq!(back, with);
        assert_eq!(build(&back, 1).unwrap().segments.list.len(), 1);

        // A file of an earlier version: none.
        let old = r#"{"version": 4, "components": [{"name": "c", "atoms": [{"element": "C", "pos": [0, 0, 0]}], "bonds": [], "orient": null}]}"#;
        let back = from_str(old).unwrap();
        assert!(back.components[0].segments.is_empty());
        assert!(!back.components[0].from_document_model);

        // Damaged: segments of another atom count, two monomers linked.
        let mut damaged = with.clone();
        damaged.components[0].segments.of_atom.push(None);
        damaged.components.push(Component {
            from_document_model: true,
            ..plain
        });
        let back = from_str(&to_string(&damaged)).unwrap();
        assert!(back.components[0].segments.is_empty());
        assert_eq!(
            back.components
                .iter()
                .map(|c| c.from_document_model)
                .collect::<Vec<_>>(),
            [false, true]
        );
    }

    /// A segment a later version writes in a shape this one cannot read (a chain of two
    /// letters, a colour of four values, a colour rule carrying data) is left out, its atoms in
    /// none, the monomer's other segments and the rest of the design kept; segments that cannot
    /// be read at all are none. The file opens either way.
    #[test]
    fn a_segment_this_version_cannot_read_is_left_out() {
        use crate::three_d::Segments;
        let atoms: Vec<Atom3d> = (0..4)
            .map(|i| Atom3d {
                element: "C".into(),
                pos: [f64::from(i), 0.0, 0.0],
                ..Default::default()
            })
            .collect();
        let (segments, first) = Segments::default().with_new(&[0, 1], 4).unwrap();
        let (segments, second) = segments.with_new(&[2, 3], 4).unwrap();
        let design = Design {
            components: vec![Component {
                name: "c".into(),
                atoms,
                segments: segments.clone(),
                ..Default::default()
            }],
            steps: vec![Step::new_ring()],
            ..Default::default()
        };
        let text = to_string(&design);
        for later in [
            serde_json::json!("AB"),
            serde_json::json!({"Gradient": [1, 2]}),
        ] {
            let mut json: serde_json::Value = serde_json::from_str(&text).unwrap();
            let segment = &mut json["components"][0]["segments"]["list"][0];
            assert_eq!(segment["id"], first);
            if later.is_string() {
                segment["chain"] = later;
                segment["rgb"] = serde_json::json!([1, 2, 3, 4]);
            } else {
                segment["color"] = later;
            }
            let back = from_str(&json.to_string()).unwrap();
            let read = &back.components[0].segments;
            assert_eq!(read.list, [segments.segment(second).unwrap().clone()]);
            assert_eq!(read.of_atom, [None, None, Some(second), Some(second)]);
            assert_eq!(back.steps, design.steps);
            assert_eq!(back.components[0].atoms, design.components[0].atoms);
        }

        let mut json: serde_json::Value = serde_json::from_str(&text).unwrap();
        json["components"][0]["segments"] = serde_json::json!({"of_atom": "later", "list": []});
        let back = from_str(&json.to_string()).unwrap();
        assert!(back.components[0].segments.is_empty());
        assert_eq!(back.components[0].atoms, design.components[0].atoms);
    }

    #[test]
    fn other_files_and_newer_versions_are_refused() {
        let _lang = crate::i18n::ScopedLanguage::new(crate::i18n::Lang::Ja);
        assert!(matches!(from_str("not json"), Err(Error::Invalid(_))));
        assert!(matches!(from_str("{}"), Err(Error::Invalid(_))));
        let newer = from_str(r#"{"version": 99, "components": []}"#).unwrap_err();
        assert!(matches!(newer, Error::Newer(99)));
        assert!(newer.to_string().contains("新しい版"));
        // Missing optional parts default.
        let empty = from_str(r#"{"version": 1}"#).unwrap();
        assert_eq!(empty, Design::default());
    }

    /// An assembly without a move/rotate step is written exactly as the release before the
    /// step (v0.1.0, which reads up to version 2) wrote it, so that release still opens it.
    #[test]
    fn an_assembly_without_a_transform_is_written_as_version_2() {
        use crate::assembly::model::Array;
        let design = Design {
            components: vec![Component {
                name: "c".into(),
                atoms: vec![Atom3d {
                    element: "C".into(),
                    pos: [0.0, 0.5, -1.0],
                    ..Default::default()
                }],
                bonds: Vec::new(),
                orient: None,
                ..Default::default()
            }],
            steps: vec![Step::Array(Array {
                enabled: true,
                n: 3,
                offset: [0.0, 0.0, 3.5],
                euler_deg: [0.0; 3],
            })],
            excluded: vec![1],
            ..Default::default()
        };
        let text = to_string(&design);
        assert_eq!(text, GOLDEN_V2);
        assert_eq!(from_str(&text).unwrap(), design);
    }

    /// What v0.1.0's `to_string` writes for the design in
    /// [`an_assembly_without_a_transform_is_written_as_version_2`].
    const GOLDEN_V2: &str = r#"{
  "version": 2,
  "components": [
    {
      "name": "c",
      "atoms": [
        {
          "element": "C",
          "pos": [
            0.0,
            0.5,
            -1.0
          ]
        }
      ],
      "bonds": [],
      "orient": null
    }
  ],
  "base": 0,
  "steps": [
    {
      "Array": {
        "enabled": true,
        "n": 3,
        "offset": [
          0.0,
          0.0,
          3.5
        ],
        "euler_deg": [
          0.0,
          0.0,
          0.0
        ]
      }
    }
  ],
  "manual": [],
  "excluded": [
    1
  ]
}"#;

    /// A move/rotate step is saved with its pivot and opens to the same build; a version 2
    /// file (written before the step existed) still opens.
    #[test]
    fn a_transform_step_is_saved_and_older_files_still_open() {
        use crate::assembly::model::{Pivot, Transform};
        let design = Design {
            components: vec![Component {
                name: "co".into(),
                atoms: vec![
                    Atom3d {
                        element: "C".into(),
                        pos: [0.0; 3],
                        ..Default::default()
                    },
                    Atom3d {
                        element: "O".into(),
                        pos: [1.13, 0.0, 0.0],
                        ..Default::default()
                    },
                ],
                bonds: Vec::new(),
                orient: None,
                ..Default::default()
            }],
            steps: vec![
                Step::new_ring(),
                Step::Transform(Transform {
                    enabled: true,
                    offset: [1.5, -2.0, 0.25],
                    euler_deg: [10.0, 20.0, 30.0],
                    pivot: Pivot::Origin,
                }),
                Step::new_transform(),
            ],
            ..Default::default()
        };
        let text = to_string(&design);
        assert!(text.contains("\"version\": 3"));
        let back = from_str(&text).unwrap();
        assert_eq!(back, design);
        assert_eq!(build(&back, 1).unwrap(), build(&design, 1).unwrap());

        // A disabled one still needs version 3: an older app could not read the step.
        let off = Design {
            steps: vec![{
                let mut t = Step::new_transform();
                *t.enabled_mut() = false;
                t
            }],
            ..Default::default()
        };
        assert!(to_string(&off).contains("\"version\": 3"));
        assert_eq!(from_str(&to_string(&off)).unwrap(), off);

        let old = r#"{"version": 2, "components": [{"name": "c", "atoms": [{"element": "C", "pos": [0, 0, 0]}], "bonds": []}], "steps": [{"Array": {"enabled": true, "n": 3, "offset": [0, 0, 3.5], "euler_deg": [0, 0, 0]}}]}"#;
        let design = from_str(old).unwrap();
        assert_eq!(design.steps.len(), 1);
        assert_eq!(design.molecule_count(), 3);
    }

    /// An arc step is saved with its options as version 4 and opens to the same build.
    #[test]
    fn a_bend_step_is_saved_as_version_4() {
        use crate::assembly::model::{Bend, BendOrient, Pivot};
        let design = Design {
            components: vec![Component {
                name: "co".into(),
                atoms: vec![
                    Atom3d {
                        element: "C".into(),
                        pos: [0.0; 3],
                        ..Default::default()
                    },
                    Atom3d {
                        element: "O".into(),
                        pos: [1.13, 0.0, 0.0],
                        ..Default::default()
                    },
                ],
                bonds: Vec::new(),
                orient: None,
                ..Default::default()
            }],
            steps: vec![
                Step::new_stack(),
                Step::new_transform(),
                Step::Bend(Bend {
                    enabled: true,
                    radius: 12.5,
                    direction_deg: -30.0,
                    pivot: Pivot::Origin,
                    orient: BendOrient::Keep,
                }),
            ],
            ..Default::default()
        };
        let text = to_string(&design);
        assert!(text.contains("\"version\": 4"));
        let back = from_str(&text).unwrap();
        assert_eq!(back, design);
        assert_eq!(build(&back, 1).unwrap(), build(&design, 1).unwrap());

        // Without the options (as a hand-written file might be) it bends about the centroid,
        // turning the molecules with the arc.
        let bare = r#"{"version": 4, "steps": [{"Bend": {"enabled": true, "radius": 10, "direction_deg": 0}}]}"#;
        assert_eq!(
            from_str(bare).unwrap().steps,
            vec![Step::Bend(Bend {
                enabled: true,
                radius: 10.0,
                direction_deg: 0.0,
                pivot: Pivot::Centroid,
                orient: BendOrient::Tangent,
            })]
        );
    }

    #[test]
    fn a_crystal_step_is_saved_with_its_operations_as_text() {
        use crate::assembly::math::Cell;
        use crate::assembly::model::Lattice;
        use crate::assembly::symop;
        let design = Design {
            components: vec![Component {
                name: "co".into(),
                atoms: vec![
                    Atom3d {
                        element: "C".into(),
                        pos: [0.0; 3],
                        ..Default::default()
                    },
                    Atom3d {
                        element: "O".into(),
                        pos: [1.13, 0.0, 0.0],
                        ..Default::default()
                    },
                ],
                bonds: Vec::new(),
                orient: None,
                ..Default::default()
            }],
            steps: vec![Step::Lattice(Lattice {
                enabled: true,
                cell: Cell {
                    a: 5.1,
                    b: 6.2,
                    c: 7.3,
                    alpha: 90.0,
                    beta: 98.5,
                    gamma: 90.0,
                },
                reps: [2, 1, 3],
                symops: symop::parse_list("x,y,z\n-x,y+1/2,-z+1/2\n-x,-y,-z\nx,-y+1/2,z+1/2")
                    .unwrap(),
            })],
            ..Default::default()
        };
        let text = to_string(&design);
        assert!(text.contains("\"-x,y+1/2,-z+1/2\""), "{text}");
        let back = from_str(&text).unwrap();
        assert_eq!(back, design);
        assert_eq!(build(&back, 1).unwrap(), build(&design, 1).unwrap());
        // A damaged operation is reported, not ignored.
        let broken = text.replace("-x,y+1/2,-z+1/2", "-x,y+1/2");
        assert!(matches!(from_str(&broken), Err(Error::Invalid(_))));
    }

    #[test]
    fn a_file_asking_for_absurd_counts_is_refused() {
        let _lang = crate::i18n::ScopedLanguage::new(crate::i18n::Lang::En);
        let component =
            r#"{"name": "c", "atoms": [{"element": "C", "pos": [0, 0, 0]}], "bonds": []}"#;
        let with_steps = |steps: &str| {
            format!(r#"{{"version": 2, "components": [{component}], "steps": [{steps}]}}"#)
        };
        let ring = r#"{"Ring": {"enabled": true, "n": 4294967295, "radius": 5, "tilt_deg": 0}}"#;
        let err = from_str(&with_steps(ring)).unwrap_err();
        assert!(matches!(err, Error::Invalid(_)), "{err}");
        assert!(err.to_string().contains("4294967295"), "{err}");
        let crystal = r#"{"Lattice": {"enabled": true, "cell": {"a": 5, "b": 5, "c": 5, "alpha": 90, "beta": 90, "gamma": 90}, "reps": [1, 4000000000, 1], "symops": ["x,y,z"]}}"#;
        assert!(matches!(
            from_str(&with_steps(crystal)),
            Err(Error::Invalid(_))
        ));
        // At the fields' limits the file opens.
        let ring = ring.replace("4294967295", &MAX_STEP_COPIES.to_string());
        assert!(from_str(&with_steps(&ring)).is_ok());
        let reps = format!("[1, {MAX_REPEATS}, 1]");
        let crystal = crystal.replace("[1, 4000000000, 1]", &reps);
        assert!(from_str(&with_steps(&crystal)).is_ok());
    }

    #[test]
    fn excluded_copies_are_read_sorted_once_each() {
        let text = r#"{"version": 2, "components": [{"name": "c", "atoms": [{"element": "C", "pos": [0, 0, 0]}], "bonds": []}], "steps": [{"Ring": {"enabled": true, "n": 3, "radius": 5, "tilt_deg": 0}}], "excluded": [2, 0, 2, 2, 2]}"#;
        let design = from_str(text).unwrap();
        assert_eq!(design.excluded, vec![0, 2]);
        assert_eq!(design.molecule_count(), 1);
    }

    #[test]
    fn a_failed_save_leaves_the_assembly_that_was_there() {
        let dir = std::env::temp_dir().join(format!("odasm-atomic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("kept.odasm");
        let before = Design {
            steps: vec![Step::new_ring()],
            ..Default::default()
        };
        save(&path, &before).unwrap();
        // A save that cannot replace the file (here: a directory is in the way) fails whole.
        let blocked = dir.join("blocked.odasm");
        std::fs::create_dir_all(blocked.join("inside")).unwrap();
        assert!(matches!(save(&blocked, &before), Err(Error::Io(_))));
        assert!(blocked.join("inside").is_dir());
        assert_eq!(open(&path).unwrap(), before);
        // A save that works replaces it, and leaves no temporary file behind.
        let after = Design::default();
        save(&path, &after).unwrap();
        assert_eq!(open(&path).unwrap(), after);
        let left: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            left.iter()
                .all(|n| !n.starts_with(crate::fs_util::TEMP_PREFIX)),
            "{left:?}"
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}
