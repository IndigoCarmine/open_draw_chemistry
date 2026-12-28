//! The fonts of the app's own texts: Noto Sans, for every UI language, built into the app.
//!
//! So the app looks the same on every OS, in one typeface. Han characters are shared by Japanese
//! and both Chinese scripts but drawn differently, so the UI language's own font comes first
//! ([`definitions`]). The files are made by `scripts/ui-fonts.py`, which gives them all the same
//! line (ascent, descent and gap): egui centres a font it falls back to by its line, so Latin
//! letters and kanji in one text stand on one baseline only if their fonts' lines are alike.
//!
//! What they lack (a rare character in a file's name) comes from the system fonts, found on
//! demand for each character by [`egui_system_font_provider`], which is told the UI language's
//! locale for the same reason. Those have lines of their own: Hiragino's gap is half an em, which
//! put it three points above the letters beside it. [`OnBaseline`] shifts each by the difference.
//!
//! A drawing's texts are not the app's: they are set in the drawing's fonts, by chembuider-rs.

use std::sync::Arc;

use egui::epaint::text::{FallbackRequest, FontInsert, FontProvider};
use egui::{FontData, FontDefinitions, FontFamily};

use super::Lang;

impl Lang {
    /// The locale the system font fallback picks CJK fonts by, or `None` for the OS locale.
    pub fn font_locale(self) -> Option<&'static str> {
        match self {
            Lang::Ja => Some("ja"),
            Lang::ZhHans => Some("zh-Hans"),
            Lang::ZhHant => Some("zh-Hant"),
            Lang::Ko => Some("ko"),
            _ => None,
        }
    }
}

/// The fonts built in, for the texts in `lang`: Noto Sans, and for CJK characters the font of
/// `lang` before the others.
fn definitions(lang: Lang) -> FontDefinitions {
    macro_rules! font {
        ($file:literal) => {
            (
                $file,
                include_bytes!(concat!("../../assets/fonts/", $file)).as_slice(),
            )
        };
    }
    let latin = font!("NotoSans.ttf");
    let mut cjk = [
        (Lang::Ja, font!("NotoSansJP.otf")),
        (Lang::ZhHans, font!("NotoSansSC.otf")),
        (Lang::ZhHant, font!("NotoSansTC.otf")),
        (Lang::Ko, font!("NotoSansKR.otf")),
    ];
    cjk.sort_by_key(|(of, _)| *of != lang);
    let noto: Vec<_> = std::iter::once(latin)
        .chain(cjk.map(|(_, font)| font))
        .collect();

    let mut fonts = FontDefinitions::default();
    for &(name, data) in &noto {
        fonts
            .font_data
            .insert(name.to_owned(), Arc::new(FontData::from_static(data)));
    }
    let names = || noto.iter().map(|(name, _)| (*name).to_owned());
    // Before egui's own font, whose place it takes, and after the monospace one.
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .splice(0..0, names());
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .splice(1..1, names());
    fonts
}

/// Install the fonts and font providers for `lang` on `ctx`, replacing the ones there (eframe's system
/// font fallback, which follows the OS locale only). The named-font provider of the structure
/// editor (chembuider-rs) is installed with them, so replacing does not lose it.
///
/// The fonts are rebuilt at the start of the next pass, so this is cheap to call on a switch.
pub fn install(ctx: &egui::Context, lang: Lang) {
    let system = egui_system_font_provider::SystemFontProvider::new();
    let system = match lang.font_locale() {
        Some(locale) => system.with_locale(Some(locale)),
        None => system,
    };
    ctx.set_fonts(definitions(lang));
    ctx.set_font_providers(vec![
        Arc::new(OnBaseline(system)),
        Arc::new(chembuider_rs::widget::fonts::SystemFontProvider),
    ]);
}

/// The fonts `P` finds for characters the installed ones lack, set on the baseline of the font
/// they stand in for.
struct OnBaseline<P>(P);

impl<P: FontProvider> FontProvider for OnBaseline<P> {
    fn fonts_for_family(&self, family: &FontFamily) -> Vec<FontInsert> {
        self.0.fonts_for_family(family)
    }

    fn font_for(&self, request: &FallbackRequest<'_>) -> Option<FontInsert> {
        let mut found = self.0.font_for(request)?;
        let main = main_font(request.family).and_then(|font| Metrics::of(&font));
        if let (Some(main), Some(metrics)) = (main, Metrics::of(&found.data)) {
            found.data.tweak.y_offset_factor += main.shift_of(metrics);
            // egui keeps one font a name, and the shift is this family's.
            found.name = format!("{}:{}", found.name, request.family);
        }
        Some(found)
    }
}

/// The first font of `family`, which its lines are laid out by.
fn main_font(family: &FontFamily) -> Option<FontData> {
    if let FontFamily::Name(_) = family {
        let fonts = chembuider_rs::widget::fonts::SystemFontProvider.fonts_for_family(family);
        return fonts.into_iter().next().map(|font| font.data);
    }
    // The first is the same in every language.
    let fonts = definitions(Lang::En);
    let name = fonts.families.get(family)?.first()?;
    fonts.font_data.get(name).map(|font| (**font).clone())
}

/// A font's vertical metrics, in ems.
#[derive(Debug, Clone, Copy)]
struct Metrics {
    ascent: f32,
    /// Of a line: ascent, descent and line gap.
    height: f32,
}

impl Metrics {
    /// As egui takes them from the font.
    fn of(font: &FontData) -> Option<Self> {
        use skrifa::MetadataProvider as _;
        let face = skrifa::FontRef::from_index(font.bytes(), font.index).ok()?;
        let size = skrifa::instance::Size::new(1.0);
        let m = face.metrics(size, skrifa::instance::LocationRef::default());
        Some(Self {
            ascent: m.ascent,
            height: m.ascent - m.descent + m.leading,
        })
    }

    /// How far down a font of metrics `other`, centred on a line of this one's, has to go for
    /// their baselines to meet.
    fn shift_of(self, other: Self) -> f32 {
        self.ascent - (other.ascent + 0.5 * (self.height - other.height))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line with a 2 em gap in it is centred with its baseline half of that too high.
    #[test]
    fn the_shift_makes_up_for_a_fonts_line_gap() {
        let latin = Metrics {
            ascent: 0.9,
            height: 1.2,
        };
        assert!(latin.shift_of(latin).abs() < 1e-6);
        let gap = Metrics {
            ascent: 0.9,
            height: 3.2,
        };
        assert!((latin.shift_of(gap) - 1.0).abs() < 1e-6);
    }

    /// The shift is by the font it stands in for, so a font found for two families is two.
    #[test]
    fn a_found_font_is_shifted_and_named_for_its_family() {
        let hack = || {
            let fonts = egui::FontDefinitions::default();
            let name = &fonts.families[&FontFamily::Monospace][0];
            (*fonts.font_data[name]).clone()
        };
        let finder = move |_: &FallbackRequest<'_>| Some(FontInsert::new("hack", hack(), vec![]));
        let provider = OnBaseline(finder);
        let found = |family: &FontFamily| {
            let request = FallbackRequest {
                cluster: "x",
                family,
            };
            provider.font_for(&request).unwrap()
        };
        let own = found(&FontFamily::Monospace);
        assert!(own.data.tweak.y_offset_factor.abs() < 1e-6);
        let other = found(&FontFamily::Proportional);
        assert_ne!(own.name, other.name);
        let main = Metrics::of(&main_font(&FontFamily::Proportional).unwrap()).unwrap();
        let expected = main.shift_of(Metrics::of(&hack()).unwrap());
        assert_eq!(other.data.tweak.y_offset_factor, expected);
    }

    /// The fonts built in have one line, so egui sets them on one baseline.
    #[test]
    fn the_built_in_fonts_have_the_same_line() {
        let fonts = definitions(Lang::Ja);
        let of = |name: &str| Metrics::of(&fonts.font_data[name]).unwrap();
        let main = of("NotoSans.ttf");
        for name in fonts
            .font_data
            .keys()
            .filter(|name| name.starts_with("Noto") && name.contains('.'))
        {
            let m = of(name);
            assert!(
                (m.ascent - main.ascent).abs() < 1e-3 && (m.height - main.height).abs() < 1e-3,
                "{name}: {m:?}"
            );
        }
    }

    /// Every character of the app's texts is in them: run `scripts/ui-fonts.py` if not. But for
    /// the simplified livermorium, which Noto Sans lacks.
    #[test]
    fn the_built_in_fonts_have_every_character_of_the_ui() {
        use skrifa::MetadataProvider as _;
        let fonts = definitions(Lang::En);
        let faces: Vec<_> = fonts.families[&FontFamily::Proportional]
            .iter()
            .map(|name| {
                skrifa::FontRef::new(fonts.font_data[name].bytes())
                    .unwrap()
                    .charmap()
            })
            .collect();
        let locales = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("locales");
        let mut missing = std::collections::BTreeSet::new();
        for file in std::fs::read_dir(locales).unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_some_and(|e| e == "toml") {
                let text = std::fs::read_to_string(path).unwrap();
                missing.extend(
                    text.chars()
                        .filter(|c| !c.is_control() && faces.iter().all(|f| f.map(*c).is_none())),
                );
            }
        }
        missing.remove(&'𫟷');
        assert!(missing.is_empty(), "{missing:?}");
    }

    /// Han characters are drawn in the UI language's font.
    #[test]
    fn the_ui_languages_font_comes_first() {
        for (lang, font) in [
            (Lang::Ja, "NotoSansJP.otf"),
            (Lang::ZhHans, "NotoSansSC.otf"),
            (Lang::ZhHant, "NotoSansTC.otf"),
            (Lang::Ko, "NotoSansKR.otf"),
        ] {
            let fonts = definitions(lang);
            assert_eq!(
                fonts.families[&FontFamily::Proportional][..2],
                ["NotoSans.ttf", font]
            );
            assert_eq!(
                fonts.families[&FontFamily::Monospace][1..3],
                ["NotoSans.ttf", font]
            );
        }
    }
}
