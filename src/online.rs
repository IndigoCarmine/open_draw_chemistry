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
//! propane also those of petroleum fractions. Turning them back into names there tells nothing,
//! since every one of them leads to the structure it came from. So they are checked with an
//! independent source, Wikidata (<https://www.wikidata.org>, its data CC0): a number stays when
//! the substance Wikidata has it for is the structure asked about, by its InChIKey. Wikidata is sent
//! the InChIKey and the numbers. When none stays, all are given with Wikidata's names for them.
//!
//! The SMILES has no stereochemistry ([`crate::smiles`]), so what is found may be another
//! stereoisomer's; for a structure drawn with wedges no number is taken as checked.

use std::collections::BTreeMap;

use crate::update::Error;
use crate::update::http::{self, Transport};

const NCI: [&str; 1] = ["cactus.nci.nih.gov"];

const RESOLVER: &str = "https://cactus.nci.nih.gov/chemical/structure/";

const WIKIDATA: [&str; 1] = ["query.wikidata.org"];

const SPARQL: &str = "https://query.wikidata.org/sparql?format=json&query=";

/// The most numbers one question to Wikidata names; the list of a common substance has about ten.
const CHECKED_AT_ONCE: usize = 60;

/// Far more than either answer takes.
const ANSWER_LIMIT: u64 = 1024 * 1024;

/// The longest SMILES sent: servers refuse long addresses.
const SMILES_LIMIT: usize = 1000;

/// What is known of a structure. All of it may be missing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// Its IUPAC name, as NCI writes it ("PROPANE").
    pub name: Option<String>,
    /// Its CAS number, or the candidates for it, the lowest first: the usual number of a common
    /// substance was given early.
    pub cas: Vec<Cas>,
    pub check: Check,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cas {
    pub number: String,
    /// What Wikidata calls the substances with this number, in English.
    pub names: Vec<String>,
}

/// What Wikidata said about the numbers of a [`Found`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Check {
    /// They are those of this structure; the others are left out.
    Same,
    /// None could be told to be of this structure: all are there.
    #[default]
    Undecided,
    /// It could not be asked: all are there.
    Failed,
}

/// A substance of Wikidata with one of its CAS numbers.
struct Entry {
    number: String,
    key: Option<String>,
    name: Option<String>,
}

/// Look up `smiles`. A structure that is not known is no error, nor is it when only Wikidata
/// cannot be asked. `stereo`: the structure was drawn with a configuration `smiles` lacks.
pub fn look_up(transport: &dyn Transport, smiles: &str, stereo: bool) -> Result<Found, Error> {
    let name = ask(transport, smiles, "iupac_name")?;
    let numbers = cas_numbers(&ask(transport, smiles, "cas")?);
    let key = inchikey(&ask(transport, smiles, "stdinchikey")?);
    let name = name
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(str::to_owned);
    let (cas, check) = match entries(transport, &numbers, key.as_deref()) {
        Ok(entries) => checked(&numbers, key.filter(|_| !stereo).as_deref(), &entries),
        Err(_) => (unnamed(&numbers), Check::Failed),
    };
    Ok(Found { name, cas, check })
}

fn unnamed(numbers: &[String]) -> Vec<Cas> {
    let cas = |number: &String| Cas {
        number: number.clone(),
        names: vec![],
    };
    numbers.iter().map(cas).collect()
}

/// `numbers` (NCI's) with the names of `entries`: only those of the substance with the InChIKey
/// `key`, if there are any. A number both sources give goes before one only Wikidata has.
fn checked(numbers: &[String], key: Option<&str>, entries: &[Entry]) -> (Vec<Cas>, Check) {
    let named = |number: &str| {
        let of_number = entries.iter().filter(|e| e.number == number);
        let mut names: Vec<String> = of_number.filter_map(|e| e.name.clone()).collect();
        names.sort_unstable();
        names.dedup();
        Cas {
            number: number.to_owned(),
            names,
        }
    };
    let same: BTreeMap<u64, &str> = entries
        .iter()
        .filter(|e| key.is_some() && e.key.as_deref() == key)
        .filter_map(|e| Some((cas_value(&e.number)?, e.number.as_str())))
        .collect();
    let both = same.values().filter(|n| numbers.iter().any(|m| m == *n));
    let mut cas: Vec<Cas> = both.map(|n| named(n)).collect();
    if cas.is_empty() {
        cas = same.values().map(|n| named(n)).collect();
    }
    if cas.is_empty() {
        (numbers.iter().map(|n| named(n)).collect(), Check::Undecided)
    } else {
        (cas, Check::Same)
    }
}

/// What Wikidata has with one of the CAS numbers `numbers` (P231) or the InChIKey `key` (P235).
fn entries(
    transport: &dyn Transport,
    numbers: &[String],
    key: Option<&str>,
) -> Result<Vec<Entry>, Error> {
    if numbers.is_empty() && key.is_none() {
        return Ok(vec![]);
    }
    let url = question(numbers, key);
    let answer = http::read_limited_from(&WIKIDATA, transport, &url, ANSWER_LIMIT)?;
    let answer: serde_json::Value =
        serde_json::from_slice(&answer).map_err(|e| Error::Malformed(e.to_string()))?;
    let rows = answer["results"]["bindings"]
        .as_array()
        .ok_or_else(|| Error::Malformed("no bindings".to_owned()))?;
    let value = |row: &serde_json::Value, of: &str| row[of]["value"].as_str().map(str::to_owned);
    Ok(rows
        .iter()
        .filter_map(|row| {
            Some(Entry {
                number: value(row, "cas").filter(|n| cas_value(n).is_some())?,
                key: value(row, "key"),
                name: value(row, "name"),
            })
        })
        .collect())
}

/// The URL that asks Wikidata for [`entries`].
pub(crate) fn question(numbers: &[String], key: Option<&str>) -> String {
    // Both have been read as a number and a key, so nothing in them can end the quotes.
    let quoted: Vec<String> = numbers
        .iter()
        .take(CHECKED_AT_ONCE)
        .map(|n| format!("\"{n}\""))
        .collect();
    let mut either = vec![format!(
        "{{ VALUES ?cas {{ {} }} ?i wdt:P231 ?cas. }}",
        quoted.join(" ")
    )];
    if let Some(key) = key {
        either.push(format!("{{ ?i wdt:P235 \"{key}\"; wdt:P231 ?cas. }}"));
    }
    let query = format!(
        "SELECT DISTINCT ?cas ?key ?name WHERE {{ {} OPTIONAL {{ ?i wdt:P235 ?key. }} \
         OPTIONAL {{ ?i rdfs:label ?name. FILTER(LANG(?name) = \"en\") }} }}",
        either.join(" UNION ")
    );
    format!("{SPARQL}{}", escaped(&query))
}

/// The standard InChIKey in `text` ("InChIKey=ATUOYWHBWRKTHZ-UHFFFAOYSA-N").
fn inchikey(text: &str) -> Option<String> {
    let key = text.lines().next()?.trim();
    let key = key.strip_prefix("InChIKey=").unwrap_or(key);
    let parts: Vec<usize> = key.split('-').map(str::len).collect();
    let letters = key.bytes().all(|b| b.is_ascii_uppercase() || b == b'-');
    (letters && parts == [14, 10, 1]).then(|| key.to_owned())
}

/// Whether `smiles` is short enough to be sent.
pub fn fits(smiles: &str) -> bool {
    smiles.len() <= SMILES_LIMIT
}

/// NCI's answer in plain text, empty when there is none.
fn ask(transport: &dyn Transport, smiles: &str, what: &str) -> Result<String, Error> {
    // Without the resolver named, what is also a name somewhere ("CCC") could be read as that.
    let url = format!("{RESOLVER}{}/{what}?resolver=smiles", escaped(smiles));
    match http::read_limited_from(&NCI, transport, &url, ANSWER_LIMIT) {
        Ok(answer) => Ok(String::from_utf8_lossy(&answer).into_owned()),
        Err(Error::Status(404)) => Ok(String::new()),
        Err(e) => Err(e),
    }
}

/// `text` as one segment of a URL's path, or a value of its query: `#`, `[`, `+`, `=`… mean something there, or are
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

    fn numbers(found: &Found) -> Vec<&str> {
        found.cas.iter().map(|c| c.number.as_str()).collect()
    }

    /// The network with NCI's answers for `smiles`, and `wikidata` for any question to that.
    struct Network(FakeTransport, Canned);

    impl Transport for Network {
        fn get(&self, url: &str) -> Result<http::Reply, Error> {
            if !url.starts_with(SPARQL) {
                return self.0.get(url);
            }
            self.0.requests.lock().unwrap().push(url.to_owned());
            match &self.1 {
                Canned::Body(b) => Ok(http::Reply::Body(Box::new(std::io::Cursor::new(b.clone())))),
                Canned::Status(s) => Err(Error::Status(*s)),
                Canned::Redirect(_) => unreachable!(),
            }
        }
    }

    fn network(smiles: &str, [name, cas, key]: [&str; 3], wikidata: Canned) -> Network {
        let at = |what: &str| format!("{RESOLVER}{}/{what}?resolver=smiles", escaped(smiles));
        let nci = FakeTransport::default()
            .with(&at("iupac_name"), text(name))
            .with(&at("cas"), text(cas))
            .with(&at("stdinchikey"), text(key));
        Network(nci, wikidata)
    }

    /// Wikidata's answer with rows of a number, an InChIKey and a name.
    fn rows(rows: &[(&str, &str, &str)]) -> Canned {
        let rows: Vec<_> = rows
            .iter()
            .map(|(cas, key, name)| {
                serde_json::json!({"cas": {"value": cas}, "key": {"value": key}, "name": {"value": name}})
            })
            .collect();
        text(&serde_json::json!({"results": {"bindings": rows}}).to_string())
    }

    const PROPANE: &str = "ATUOYWHBWRKTHZ-UHFFFAOYSA-N";
    const ALANINE: &str = "QNAYBMKLOCPYGJ-UHFFFAOYSA-N";

    #[test]
    fn only_the_numbers_of_the_structure_are_kept() {
        // From the real answers for propane.
        let nci = [
            "PROPANE",
            "69430-33-7\n74-98-6\n6842-15-5\n74-98-6\nR 290",
            "InChIKey=ATUOYWHBWRKTHZ-UHFFFAOYSA-N",
        ];
        let wikidata = rows(&[
            ("74-98-6", PROPANE, "propane"),
            ("6842-15-5", "SAIKULLUBZKPDA-UHFFFAOYSA-N", "tetrapropylene"),
        ]);
        let network = network("CCC", nci, wikidata);
        let found = look_up(&network, "CCC", false).unwrap();
        assert_eq!(found.name.as_deref(), Some("PROPANE"));
        assert_eq!(
            (numbers(&found), found.check),
            (vec!["74-98-6"], Check::Same)
        );
    }

    #[test]
    fn without_a_match_all_are_given_with_their_names() {
        let nci = [
            "2-Aminopropanoic acid",
            "338-69-2\n56-41-7\n6898-94-8\n302-72-7",
            ALANINE,
        ];
        let wikidata = || {
            rows(&[
                ("56-41-7", "QNAYBMKLOCPYGJ-REOHCLBHSA-N", "L-alanine"),
                ("338-69-2", "QNAYBMKLOCPYGJ-UWTATZPHSA-N", "D-Alanine"),
                ("302-72-7", ALANINE, "DL-alanine"),
            ])
        };
        let smiles = "CC(N)C(O)=O";
        let flat = look_up(&network(smiles, nci, wikidata()), smiles, false).unwrap();
        assert_eq!(
            (numbers(&flat), flat.check),
            (vec!["302-72-7"], Check::Same)
        );
        // Drawn with a wedge: the racemate's number is not its number.
        let drawn = look_up(&network(smiles, nci, wikidata()), smiles, true).unwrap();
        assert_eq!(
            numbers(&drawn),
            ["56-41-7", "302-72-7", "338-69-2", "6898-94-8"]
        );
        assert_eq!(drawn.check, Check::Undecided);
        assert_eq!(drawn.cas[0].names, ["L-alanine"]);
        assert!(drawn.cas[3].names.is_empty());
    }

    #[test]
    fn a_number_nci_lacks_is_found_and_one_of_both_goes_first() {
        let wikidata = || rows(&[("74-98-6", PROPANE, "propane"), ("71-43-2", PROPANE, "x")]);
        let of = |cas| {
            let network = network("CCC", ["", cas, PROPANE], wikidata());
            let found = look_up(&network, "CCC", false).unwrap();
            numbers(&found).join(" ")
        };
        assert_eq!(of("74-98-6"), "74-98-6");
        assert_eq!(of(""), "71-43-2 74-98-6");
    }

    #[test]
    fn without_wikidata_the_candidates_stay() {
        for wikidata in [Canned::Status(429), text("busy")] {
            let nci = ["PROPANE", "68476-49-3\n74-98-6", PROPANE];
            let found = look_up(&network("CCC", nci, wikidata), "CCC", false).unwrap();
            assert_eq!(numbers(&found), ["74-98-6", "68476-49-3"]);
            assert_eq!(found.check, Check::Failed);
        }
    }

    #[test]
    fn an_unknown_structure_is_no_error_and_a_broken_server_is() {
        let base = "https://cactus.nci.nih.gov/chemical/structure/C%23C";
        let with = |status| {
            ["iupac_name", "cas", "stdinchikey"]
                .iter()
                .fold(FakeTransport::default(), |t, what| {
                    let url = format!("{base}/{what}?resolver=smiles");
                    t.with(&url, Canned::Status(status))
                })
        };
        assert_eq!(look_up(&with(404), "C#C", false).unwrap(), Found::default());
        assert!(matches!(
            look_up(&with(503), "C#C", false),
            Err(Error::Status(503))
        ));
    }

    #[test]
    fn inchikeys_are_read_strictly() {
        assert_eq!(
            inchikey("InChIKey=ATUOYWHBWRKTHZ-UHFFFAOYSA-N\n").as_deref(),
            Some(PROPANE)
        );
        for wrong in [
            "",
            "ATUOYWHBWRKTHZ",
            "ATUOYWHBWRKTHZ-UHFFFAOYS\"-N",
            "<h1>Page</h1>",
        ] {
            assert_eq!(inchikey(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn asks_no_other_host() {
        let transport = FakeTransport::default().with(
            "https://cactus.nci.nih.gov/chemical/structure/C/iupac_name?resolver=smiles",
            Canned::Redirect("https://example.com/".into()),
        );
        assert!(matches!(
            look_up(&transport, "C", false),
            Err(Error::Refused(_))
        ));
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
    fn real_nci_and_wikidata_agree_on_common_substances() {
        let transport = http::system();
        let find = |smiles, stereo| look_up(transport.as_ref(), smiles, stereo).unwrap();
        for (smiles, name, cas) in [
            ("C1=CC=C2C=CC=CC2=C1", Some("NAPHTHALENE"), "91-20-3"),
            ("CCC", Some("PROPANE"), "74-98-6"),
            ("[Na+].[Cl-]", Some("Sodium chloride"), "7647-14-5"),
        ] {
            let found = find(smiles, false);
            assert_eq!(found.name.as_deref(), name);
            assert_eq!((numbers(&found), found.check), (vec![cas], Check::Same));
        }
        // NCI has no number for DMAP.
        assert_eq!(numbers(&find("CN(C)C1=CC=NC=C1", false)), ["1122-58-3"]);
        let drawn = find("CC(N)C(O)=O", true);
        assert_eq!(drawn.check, Check::Undecided);
        assert!(
            drawn
                .cas
                .iter()
                .any(|c| c.number == "56-41-7" && !c.names.is_empty())
        );
        assert_eq!(find("FC(F)(Cl)C(Br)(I)CCCCCCCCN", false), Found::default());
    }
}
