//! The files a 3D structure is read from and written to, and what each can be used for.

use std::path::Path;

/// A format of 3D structure files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StructureFormat {
    Mol2,
    Pdb,
    Xyz,
    Mol,
    Sdf,
    /// Crystallographic Information File: written only, and only of a crystal
    /// ([`StructureFormat::needs_crystal`]).
    Cif,
}

impl StructureFormat {
    /// Those opened ([`super::read`]).
    pub const READ: [Self; 5] = [Self::Mol2, Self::Pdb, Self::Xyz, Self::Mol, Self::Sdf];
    /// Those a 3D model is exported to ([`super::export`]).
    pub const MODEL: [Self; 5] = [Self::Mol, Self::Sdf, Self::Xyz, Self::Pdb, Self::Mol2];
    /// Those every assembly can be exported to (`assembly::export`)…
    pub const ASSEMBLY: [Self; 3] = [Self::Pdb, Self::Xyz, Self::Mol2];
    /// …and those only a crystal can.
    pub const CRYSTAL: [Self; 1] = [Self::Cif];
    /// Those Save offers in the 3D and the assembly view: both can be written to them.
    pub const VIEW: [Self; 3] = [Self::Mol2, Self::Xyz, Self::Pdb];

    /// Every file extension a format of [`StructureFormat::READ`] is recognised by (lower
    /// case).
    pub const READ_EXTENSIONS: [&'static str; 8] =
        ["mol2", "pdb", "ent", "xyz", "mol", "mdl", "sdf", "sd"];

    /// The format to read a file in, by its path's extension, ignoring case.
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "mol2" => Some(Self::Mol2),
            "pdb" | "ent" => Some(Self::Pdb),
            "xyz" => Some(Self::Xyz),
            "mol" | "mdl" => Some(Self::Mol),
            "sdf" | "sd" => Some(Self::Sdf),
            _ => None,
        }
    }

    /// The extension a file is written with.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Mol2 => "mol2",
            Self::Pdb => "pdb",
            Self::Xyz => "xyz",
            Self::Mol => "mol",
            Self::Sdf => "sdf",
            Self::Cif => "cif",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Mol2 => "Tripos MOL2",
            Self::Pdb => "Protein Data Bank",
            Self::Xyz => "XYZ",
            Self::Mol => "MDL Molfile",
            Self::Sdf => "SD File",
            Self::Cif => "Crystallographic Information File",
        }
    }

    pub fn needs_crystal(self) -> bool {
        self == Self::Cif
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_format_read_is_known_by_the_extension_it_is_written_with() {
        for format in StructureFormat::READ {
            let path = format!("x.{}", format.extension());
            assert_eq!(StructureFormat::from_path(Path::new(&path)), Some(format));
        }
    }

    #[test]
    fn what_save_offers_can_be_written_of_a_model_and_of_an_assembly() {
        for format in StructureFormat::VIEW {
            assert!(StructureFormat::MODEL.contains(&format));
            assert!(StructureFormat::ASSEMBLY.contains(&format));
        }
    }
}
