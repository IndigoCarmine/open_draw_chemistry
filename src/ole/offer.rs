//! What a copy offers on Linux, whichever way it goes to the clipboard (see `linux`): our own
//! text, which pastes back here, and the picture of it, both at once.

/// The names a program asks for UTF-8 text by, on X11 and on Wayland.
const TEXT: [&str; 4] = [
    "UTF8_STRING",
    "text/plain;charset=utf-8",
    "text/plain;charset=UTF-8",
    "text/plain",
];
pub const PNG: &str = "image/png";

pub struct Offer {
    pub text: String,
    /// A PNG; `None` when nothing is drawn.
    pub picture: Option<Vec<u8>>,
}

impl Offer {
    /// The names of what there is.
    pub fn targets(&self) -> impl Iterator<Item = &'static str> {
        let picture = self.picture.is_some().then_some(PNG);
        picture.into_iter().chain(TEXT)
    }

    /// What `target` names, if it is there.
    pub fn get(&self, target: &str) -> Option<&[u8]> {
        if target == PNG {
            return self.picture.as_deref();
        }
        TEXT.contains(&target).then_some(self.text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The structure is there with the picture, and without one.
    #[test]
    fn every_target_offered_is_given_and_the_text_always() {
        for picture in [Some(b"png".to_vec()), None] {
            let offer = Offer {
                text: "酢酸".into(),
                picture,
            };
            assert!(offer.targets().all(|t| offer.get(t).is_some()));
            let named = offer.targets().any(|t| t == PNG);
            assert_eq!(named, offer.picture.is_some());
            assert_eq!(offer.get(PNG), offer.picture.as_deref());
            for name in TEXT {
                assert_eq!(offer.get(name), Some("酢酸".as_bytes()));
            }
            assert_eq!(offer.get("STRING"), None, "Latin-1 cannot hold it");
        }
    }
}
