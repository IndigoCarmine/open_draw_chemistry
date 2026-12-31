//! The IUPAC name of a structure looked up online: the NCI/CADD Chemical Identifier
//! Resolver (<https://cactus.nci.nih.gov/chemical/structure>), a public service of the US National
//! Cancer Institute.
//!
//! The structure is sent as its SMILES, and the service logs the structures it is sent
//! (<https://cactus.nci.nih.gov/ncicadd/privacy.html>), so nothing is asked before the user has
//! agreed (see [`crate::ui::online_row`]). Its answers come without any warranty, and none of them
//! is kept in a file.
//!
//! The SMILES has no stereochemistry ([`crate::smiles`]), so what is found may be another
//! stereoisomer's name.

use crate::update::Error;
use crate::update::http::{self, Transport};

/// The one host asked.
const HOSTS: [&str; 1] = ["cactus.nci.nih.gov"];

const RESOLVER: &str = "https://cactus.nci.nih.gov/chemical/structure/";

/// Far more than the longest name takes.
const ANSWER_LIMIT: u64 = 64 * 1024;

/// The longest SMILES sent: servers refuse long addresses.
const SMILES_LIMIT: usize = 1000;

/// The IUPAC name the service has for `smiles`, as written there ("PROPANE"). A structure it does
/// not know is no error.
pub fn look_up(transport: &dyn Transport, smiles: &str) -> Result<Option<String>, Error> {
    // Without the resolver named, what is also a name somewhere ("CCC") could be read as that.
    let url = format!("{RESOLVER}{}/iupac_name?resolver=smiles", escaped(smiles));
    match http::read_limited_from(&HOSTS, transport, &url, ANSWER_LIMIT) {
        Ok(answer) => Ok(String::from_utf8_lossy(&answer)
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .map(str::to_owned)),
        Err(Error::Status(404)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Whether `smiles` is short enough to be sent.
pub fn fits(smiles: &str) -> bool {
    smiles.len() <= SMILES_LIMIT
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::http::testing::{Canned, FakeTransport};

    #[test]
    fn reads_the_name() {
        let transport = FakeTransport::default().with(
            "https://cactus.nci.nih.gov/chemical/structure/CCC/iupac_name?resolver=smiles",
            Canned::Body(b"PROPANE\n".to_vec()),
        );
        let found = look_up(&transport, "CCC").unwrap();
        assert_eq!(found.as_deref(), Some("PROPANE"));
    }

    #[test]
    fn an_unknown_structure_is_no_error_and_a_broken_server_is() {
        let url = "https://cactus.nci.nih.gov/chemical/structure/C%23C/iupac_name?resolver=smiles";
        let with = |status| FakeTransport::default().with(url, Canned::Status(status));
        assert_eq!(look_up(&with(404), "C#C").unwrap(), None);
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

    /// The real thing, by hand: `cargo test real_nci -- --ignored`.
    #[test]
    #[ignore = "needs the network"]
    fn real_nci_names_common_substances() {
        let transport = http::system();
        let name = |smiles| look_up(transport.as_ref(), smiles).unwrap();
        assert_eq!(name("C1=CC=C2C=CC=CC2=C1").as_deref(), Some("NAPHTHALENE"));
        assert_eq!(name("[Na+].[Cl-]").as_deref(), Some("Sodium chloride"));
        assert_eq!(name("FC(F)(Cl)C(Br)(I)CCCCCCCCN"), None);
    }
}
