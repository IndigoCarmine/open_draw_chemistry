use super::*;
/// Writes the files to open in ChemDraw, into the directory `CHECK_FILES` names.
#[test]
#[ignore = "it writes files"]
fn write_check_files() {
    let dir = std::path::PathBuf::from(std::env::var_os("CHECK_FILES").expect("CHECK_FILES"));
    let mut m = Molecule::default();
    let atoms = put(&mut m, "CC(O)c1ccccc1", [6.0, 6.0]);
    let bond = m.bond_between(atoms[1], atoms[2]).unwrap().id;
    m.bond_by_id_mut(bond).unwrap().stereo = BondStereo::WedgeUp;
    let low = atoms.iter().map(|&a| m.atom_by_id(a).unwrap().pos);
    let low = low.fold([0.0f32; 2], |b, p| if p[1] > b[1] { p } else { b });
    let caption = m.add_text([low[0], low[1] + 1.4], "1");
    let (id, _) = m.name_compound(atoms[0], "1", Some(caption)).unwrap();
    m.add_compound_label(id, [6.0, 14.0]).unwrap();
    m.add_arrow([8.0, 14.0], [14.0, 14.0], ArrowKind::Reaction);
    let text = m.add_text([8.4, 13.4], "{#:1} (1.2 eq), K_2CO_3");
    put(&mut m, "CC(=O)c1ccccc1", [17.0, 14.0]);
    for (format, name) in [(Format::Cdxml, "cdxml"), (Format::Cdx, "cdx")] {
        let bytes = encode(format, &m, None).unwrap();
        let read = decode(format, &bytes).unwrap().molecule;
        assert_eq!(read.compounds().len(), 1);
        assert_eq!(read.object_by_id(text), m.object_by_id(text));
        std::fs::write(dir.join(format!("check-in-chemdraw.{name}")), bytes).unwrap();
    }
}
