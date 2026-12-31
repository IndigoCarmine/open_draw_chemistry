//! Names and CAS numbers of a structure looked up online: the NCI/CADD Chemical Identifier
//! Resolver (<https://cactus.nci.nih.gov/chemical/structure>), a public service of the US National
//! Cancer Institute.
//!
//! The structure is sent as its SMILES, and the service logs the structures it is sent
//! (<https://cactus.nci.nih.gov/ncicadd/privacy.html>), so nothing is asked before the user has
//! agreed (see [`crate::ui::online_row`]). Its answers come without any warranty, and none of them
//! is kept in a file.
//!
//! What it calls the CAS numbers of a structure are all numbers any source ever gave to it: for
//! propane also those of petroleum fractions, and nothing tells which one is right. They are
//! candidates, never one number. The SMILES has no stereochemistry ([`crate::smiles`]), so what
//! is found may be another stereoisomer's.

use crate::update::Error;
use crate::update::http::{self, Transport};

/// The one host asked.
const HOSTS: [&str; 1] = ["cactus.nci.nih.gov"];

const RESOLVER: &str = "https://cactus.nci.nih.gov/chemical/structure/";

/// Far more than the longest list of numbers takes.
const ANSWER_LIMIT: u64 = 64 * 1024;

/// The longest SMILES sent: servers refuse long addresses.
const SMILES_LIMIT: usize = 1000;

/// What the service knows of a structure. Both may be missing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// Its IUPAC name, as written there ("PROPANE").
    pub name: Option<String>,
    /// The candidates for its CAS number, the lowest first: the usual number of a common
    /// substance was given early.
    pub cas: Vec<String>,
}

/// Look up `smiles`. A structure the service does not know is no error.
pub fn look_up(transport: &dyn Transport, smiles: &str) -> Result<Found, Error> {
    let name = ask(transport, smiles, "iupac_name")?;
    let cas = ask(transport, smiles, "cas")?;
    Ok(Found {
        name: name
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .map(str::to_owned),
        cas: cas_numbers(&cas),
    })
}

/// Whether `smiles` is short enough to be sent.
pub fn fits(smiles: &str) -> bool {
    smiles.len() <= SMILES_LIMIT
}

/// The answer in plain text, empty when there is none.
fn ask(transport: &dyn Transport, smiles: &str, what: &str) -> Result<String, Error> {
    // Without the resolver named, what is also a name somewhere ("CCC") could be read as that.
    let url = format!("{RESOLVER}{}/{what}?resolver=smiles", escaped(smiles));
    match http::read_limited_from(&HOSTS, transport, &url, ANSWER_LIMIT) {
        Ok(answer) => Ok(String::from_utf8_lossy(&answer).into_owned()),
        Err(Error::Status(404)) => Ok(String::new()),
        Err(e) => Err(e),
    }
}

/// `text` as one segment of a URL's path: `#`, `[`, `+`, `=`… mean something there, or are
/// changed on the way.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~()".contains(&byte) {
            out.push(byte as char);
        } else {
            out += &format!("%{byte:02X}");
        }
    }
    out
}

/// The CAS numbers among the lines of `text`, each once, in numerical order.
fn cas_numbers(text: &str) -> Vec<String> {
    let mut numbers: Vec<(u64, String)> = text
        .lines()
        .filter_map(|line| Some((cas_value(line.trim())?, line.trim().to_owned())))
        .collect();
    numbers.sort_unstable();
    numbers.dedup();
    numbers.into_iter().map(|(_, text)| text).collect()
}

/// The digits of a CAS number ("74-98-6") as one number, when its check digit is right.
fn cas_value(text: &str) -> Option<u64> {
    let parts: Vec<&str> = text.split('-').collect();
    let [first, second, check] = parts[..] else {
        return None;
    };
    let digits = [first, second, check].concat();
    if !(2..=7).contains(&first.len())
        || second.len() != 2
        || check.len() != 1
        || !digits.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let sum: u32 = digits
        .bytes()
        .rev()
        .enumerate()
        .map(|(place, digit)| place as u32 * u32::from(digit - b'0'))
        .sum();
    (sum % 10 == u32::from(check.as_bytes()[0] - b'0')).then(|| digits.parse().ok())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::http::testing::{Canned, FakeTransport};

    fn text(body: &str) -> Canned {
        Canned::Body(body.as_bytes().to_vec())
    }

    #[test]
    fn reads_the_name_and_the_candidates() {
        // The real answers for propane.
        let transport = FakeTransport::default()
            .with(
                "https://cactus.nci.nih.gov/chemical/structure/CCC/iupac_name?resolver=smiles",
                text("PROPANE"),
            )
            .with(
                "https://cactus.nci.nih.gov/chemical/structure/CCC/cas?resolver=smiles",
                text("69430-33-7\n70913-86-9\n74-98-6\n6842-15-5\n74-98-6\nR 290"),
            );
        let found = look_up(&transport, "CCC").unwrap();
        assert_eq!(found.name.as_deref(), Some("PROPANE"));
        assert_eq!(
            found.cas,
            ["74-98-6", "6842-15-5", "69430-33-7", "70913-86-9"]
        );
    }

    #[test]
    fn an_unknown_structure_is_no_error_and_a_broken_server_is() {
        let base = "https://cactus.nci.nih.gov/chemical/structure/C%23C";
        let with = |status| {
            FakeTransport::default()
                .with(
                    &format!("{base}/iupac_name?resolver=smiles"),
                    Canned::Status(status),
                )
                .with(
                    &format!("{base}/cas?resolver=smiles"),
                    Canned::Status(status),
                )
        };
        assert_eq!(look_up(&with(404), "C#C").unwrap(), Found::default());
        assert!(matches!(
            look_up(&with(503), "C#C"),
            Err(Error::Status(503))
        ));
    }

    #[test]
    fn asks_no_other_host() {
        let transport = FakeTransport::default().with(
            "https://cactus.nci.nih.gov/chemical/structure/C/iupac_name?resolver=smiles",
            Canned::Redirect("https://example.com/".into()),
        );
        assert!(matches!(look_up(&transport, "C"), Err(Error::Refused(_))));
        assert_eq!(transport.requests.lock().unwrap().len(), 1);
    }

    #[test]
    fn escapes_what_means_something_in_a_url() {
        assert_eq!(escaped("[Na+].[Cl-]"), "%5BNa%2B%5D.%5BCl-%5D");
        assert_eq!(escaped("C#CC(=O)O"), "C%23CC(%3DO)O");
    }

    #[test]
    fn cas_numbers_have_a_check_digit() {
        assert!(cas_value("50-78-2").is_some());
        assert!(cas_value("7732-18-5").is_some());
        for wrong in ["50-78-3", "5-78-2", "50-782", "UN1978", "", "50-7a-2"] {
            assert_eq!(cas_value(wrong), None, "{wrong}");
        }
    }

    /// The real thing, by hand: `cargo test real_nci -- --ignored`.
    #[test]
    #[ignore = "needs the network"]
    fn real_nci_knows_naphthalene_and_salt() {
        let transport = http::system();
        let found = look_up(transport.as_ref(), "C1=CC=C2C=CC=CC2=C1").unwrap();
        assert_eq!(found.name.as_deref(), Some("NAPHTHALENE"));
        assert_eq!(found.cas[0], "91-20-3");
        let salt = look_up(transport.as_ref(), "[Na+].[Cl-]").unwrap();
        assert!(salt.cas.contains(&"7647-14-5".to_owned()));
        let unknown = look_up(transport.as_ref(), "FC(F)(Cl)C(Br)(I)CCCCCCCCN").unwrap();
        assert_eq!(unknown, Found::default());
    }
}
