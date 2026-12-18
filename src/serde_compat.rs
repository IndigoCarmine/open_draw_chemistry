//! Reading what a later version saved: a value this version does not know is read as one it
//! does, rather than failing everything around it.
//!
//! A serde enum fails the whole deserialisation on a variant it does not have. In the app's
//! files and settings that would make one variant added in a later version turn a whole file
//! into a damaged one, or reset every setting once an earlier version is run again. So:
//!
//! - a unit enum whose default can stand in for any value reads a variant it does not know as
//!   that default ([`lenient_unit_enum!`]): the force field, the solvent, a search's method,
//!   the push's kind, the right panel's tabs (with the drawing and with the 3D model);
//! - a list a later version may add kinds of element to keeps the elements this version can
//!   read and leaves out the others ([`known_elements`]): the 3D model's restraints and
//!   dihedral interactions, a conformer search's restraints;
//! - the push's strength of each kind reads however many kinds were saved, leaving out the
//!   kinds this version does not know (see [`crate::push::Settings`]).
//!
//! What cannot be stood in for stays strict: a scan's parameters and what was scanned (a scan
//! that cannot be read is left out of a package and said to be, see
//! [`crate::io::package::Unread`]), and an assembly's steps and their options (a design that
//! needs them is of a newer `.odasm` version, refused as newer, see
//! [`crate::assembly::file::VERSION`]). The enums of the settings that already read an unknown
//! value as their default do it with `#[serde(other)]` (the view mode, the 3D style and looks,
//! the assembly view's colouring and tab).

use std::fmt;

use serde::Deserialize;
use serde::de::{DeserializeOwned, Deserializer, EnumAccess, VariantAccess, Visitor};

/// Implement `Serialize` and `Deserialize` for the unit enum `$ty`, which derives both with
/// `#[serde(remote = "Self")]` (so that the derived code is its inherent `serialize` and
/// `deserialize`): written as derived, and read as derived (its `alias`es too), except that a
/// variant it does not have reads as its `Default` (see [`unit_or_default`]).
macro_rules! lenient_unit_enum {
    ($ty:ty) => {
        impl ::serde::Serialize for $ty {
            fn serialize<S: ::serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                <$ty>::serialize(self, serializer)
            }
        }

        impl<'de> ::serde::Deserialize<'de> for $ty {
            fn deserialize<D: ::serde::Deserializer<'de>>(
                deserializer: D,
            ) -> Result<Self, D::Error> {
                $crate::serde_compat::unit_or_default(deserializer, |name| {
                    <$ty>::deserialize(::serde::de::value::StrDeserializer::<
                        ::serde::de::value::Error,
                    >::new(name))
                    .ok()
                })
            }
        }
    };
}
pub(crate) use lenient_unit_enum;

/// A unit variant, as `parse` reads its name (`None` for a name it does not know), or the
/// default for a variant it does not know. Any format serde reads enums from will do: JSON
/// writes a unit variant as its name in a string, RON as the bare name.
///
/// Only a unit variant can be read so: a variant that carries data, which no unit enum of this
/// version has, fails as it did.
pub fn unit_or_default<'de, D, T>(
    deserializer: D,
    parse: fn(&str) -> Option<T>,
) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default,
{
    Ok(parse(&unit_name(deserializer)?).unwrap_or_default())
}

/// The name of the unit variant `deserializer` holds, whatever it is: for where a variant this
/// version does not know is to be told apart from the default rather than read as it (a key
/// of the push's strengths, see [`crate::push::Settings`]).
pub fn unit_name<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    deserializer.deserialize_enum("", &[], VariantName)
}

/// The name of a unit variant, whatever it is.
struct VariantName;

impl<'de> Visitor<'de> for VariantName {
    type Value = String;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("the name of a unit variant")
    }

    fn visit_enum<A: EnumAccess<'de>>(self, data: A) -> Result<String, A::Error> {
        let (Identifier(name), variant) = data.variant()?;
        variant.unit_variant()?;
        Ok(name)
    }
}

/// A variant's name, read as an identifier, as derived code reads it: RON writes it bare,
/// which it does not read as a string.
struct Identifier(String);

impl<'de> Deserialize<'de> for Identifier {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Name;
        impl Visitor<'_> for Name {
            type Value = Identifier;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a variant name")
            }

            fn visit_str<E: serde::de::Error>(self, name: &str) -> Result<Identifier, E> {
                Ok(Identifier(name.to_owned()))
            }

            fn visit_bytes<E: serde::de::Error>(self, name: &[u8]) -> Result<Identifier, E> {
                Ok(Identifier(String::from_utf8_lossy(name).into_owned()))
            }
        }
        deserializer.deserialize_identifier(Name)
    }
}

/// For a field holding a list in a JSON file (`#[serde(deserialize_with = …)]`): the elements
/// that read as `T`, in order, leaving out those that do not — of a kind a later version
/// added, or of a shape it gave a kind this version has. What is not a list at all, or not
/// JSON, fails as it did.
pub fn known_elements<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let items = Vec::<serde_json::Value>::deserialize(deserializer)?;
    Ok(items
        .into_iter()
        .filter_map(|item| serde_json::from_value(item).ok())
        .collect())
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(remote = "Self")]
    enum Colour {
        #[default]
        Red,
        #[serde(alias = "Vert")]
        Green,
    }
    lenient_unit_enum!(Colour);

    #[derive(Debug, PartialEq, Deserialize)]
    struct Holder {
        colour: Colour,
        maybe: Option<Colour>,
        #[serde(deserialize_with = "known_elements", default)]
        list: Vec<Shape>,
    }

    #[derive(Debug, PartialEq, Deserialize)]
    enum Shape {
        Dot(u8),
        Line([u8; 2]),
    }

    /// Written as derived; read as derived, its aliases too, and an unknown variant as the
    /// default. (The settings' RON is tested with them, in `crate::app`.)
    #[test]
    fn a_unit_enum_reads_an_unknown_variant_as_its_default() {
        assert_eq!(serde_json::to_string(&Colour::Green).unwrap(), "\"Green\"");
        for (json, colour) in [
            ("\"Green\"", Colour::Green),
            ("\"Vert\"", Colour::Green),
            ("\"Red\"", Colour::Red),
            ("\"Ultraviolet\"", Colour::Red),
        ] {
            assert_eq!(
                serde_json::from_str::<Colour>(json).unwrap(),
                colour,
                "{json}"
            );
            let value: serde_json::Value = serde_json::from_str(json).unwrap();
            assert_eq!(serde_json::from_value::<Colour>(value).unwrap(), colour);
        }
        let holder: Holder =
            serde_json::from_str(r#"{"colour": "Ultraviolet", "maybe": "Infrared"}"#).unwrap();
        assert_eq!(
            (holder.colour, holder.maybe),
            (Colour::Red, Some(Colour::Red))
        );
        // Not a variant at all.
        assert!(serde_json::from_str::<Colour>("3").is_err());
    }

    /// A list keeps the elements it can read, in order, and leaves out the others.
    #[test]
    fn a_list_leaves_out_the_elements_it_cannot_read() {
        let holder: Holder = serde_json::from_str(
            r#"{"colour": "Red", "maybe": null,
                "list": [{"Dot": 1}, {"Square": [1, 2, 3]}, {"Line": [2, 3]}, {"Dot": "x"}, "Gone"]}"#,
        )
        .unwrap();
        assert_eq!(holder.list, [Shape::Dot(1), Shape::Line([2, 3])]);
        // Not a list fails as it did.
        assert!(
            serde_json::from_str::<Holder>(r#"{"colour": "Red", "maybe": null, "list": 3}"#)
                .is_err()
        );
    }
}
