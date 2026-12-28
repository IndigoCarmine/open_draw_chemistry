"""Make the fonts of the app's own texts, assets/fonts/*, from Google's Noto Sans.

The app ships one typeface for every UI language, so that it looks the same on every OS. This
takes the official files (pinned by commit and checksum) and

* leaves out the characters outside each language's standard character set, which are three
  quarters of the CJK fonts' size (a character left out is drawn with a system font); and
* gives them all the same line: ascent, descent and gap, those of the font egui is made for
  (Ubuntu Light). egui centres a font it falls back to by its line, so with different ones Latin
  letters and kanji in one text do not stand on the same baseline. With this line a capital is
  also centred beside an icon.

    python scripts/ui-fonts.py        # needs fonttools (made with 4.60 or later)

Run it after adding a character to locales/ that src/i18n/fonts.rs's tests find missing.
"""

import hashlib
import sys
import urllib.request
from io import BytesIO
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "assets" / "fonts"

NOTO = "https://raw.githubusercontent.com/notofonts/notofonts.github.io/08a5a5754f1c3f50860e46818dcc46c8f0878099"
CJK = "https://raw.githubusercontent.com/googlefonts/noto-cjk/f8d157532fbfaeda587e826d4cd5b21a49186f7c/Sans/SubsetOTF"

# In ems: Ubuntu Light's.
ASCENT, DESCENT, GAP = 0.932, 0.189, 0.028


def encodes(codec: str):
    def ok(c: str) -> bool:
        try:
            c.encode(codec)
            return True
        except UnicodeEncodeError:
            return False

    return ok


def big5_common(c: str) -> bool:
    """Big5's first level: the 5401 characters in common use."""
    try:
        code = c.encode("big5")
    except UnicodeEncodeError:
        return False
    return len(code) == 1 or code[0] <= 0xC6


# File, source, its SHA-256, and the characters to keep besides those of the locales.
FONTS = [
    (
        "NotoSans.ttf",
        f"{NOTO}/fonts/NotoSans/hinted/ttf/NotoSans-Regular.ttf",
        "478c558ea716033cd60c03438f628dfa75694dcf6b5f6d505a2f05fd2b4f3823",
        lambda c: True,
    ),
    (
        "NotoSansJP.otf",
        f"{CJK}/JP/NotoSansJP-Regular.otf",
        "dff723ba59d57d136764a04b9b2d03205544f7cd785a711442d6d2d085ac5073",
        encodes("shift_jis"),
    ),
    (
        "NotoSansSC.otf",
        f"{CJK}/SC/NotoSansSC-Regular.otf",
        "faa6c9df652116dde789d351359f3d7e5d2285a2b2a1f04a2d7244df706d5ea9",
        encodes("gb2312"),
    ),
    (
        "NotoSansTC.otf",
        f"{CJK}/TC/NotoSansTC-Regular.otf",
        "5bab0cb3c1cf89dde07c4a95a4054b195afbcfe784d69d75c340780712237537",
        big5_common,
    ),
    (
        "NotoSansKR.otf",
        f"{CJK}/KR/NotoSansKR-Regular.otf",
        "69975a0ac8472717870aefeab0a4d52739308d90856b9955313b2ad5e0148d68",
        # Hangul only: Korean is hardly written in Han characters, and other fonts have those.
        lambda c: encodes("euc_kr")(c) and not "\u4e00" <= c <= "\u9fff",
    ),
]


def symbol(c: str) -> bool:
    """Arrows, operators, keys, CJK punctuation and full-width forms, which every font keeps."""
    return "\u2000" <= c <= "\u2bff" or "\u3000" <= c <= "\u30ff" or "\uff00" <= c <= "\uffef"


def make(source: bytes, keep) -> bytes:
    font = TTFont(BytesIO(source), recalcTimestamp=False)
    options = subset.Options()
    options.layout_features = ["kern", "mark", "mkmk", "ccmp", "locl"]
    options.name_IDs = ["*"]
    options.notdef_outline = True
    options.recalc_timestamp = False
    subsetter = subset.Subsetter(options)
    subsetter.populate(unicodes=[c for c in font.getBestCmap() if keep(chr(c)) or symbol(chr(c))])
    subsetter.subset(font)
    em = font["head"].unitsPerEm
    line = (round(ASCENT * em), -round(DESCENT * em), round(GAP * em))
    font["hhea"].ascent, font["hhea"].descent, font["hhea"].lineGap = line
    os2 = font["OS/2"]
    os2.sTypoAscender, os2.sTypoDescender, os2.sTypoLineGap = line
    out = BytesIO()
    font.save(out)
    return out.getvalue()


def main() -> None:
    texts = {c for f in (ROOT / "locales").glob("*.toml") for c in f.read_text(encoding="utf-8")}
    OUT.mkdir(parents=True, exist_ok=True)
    for name, url, sha256, keep in FONTS:
        with urllib.request.urlopen(url) as response:
            source = response.read()
        if hashlib.sha256(source).hexdigest() != sha256:
            sys.exit(f"{url} is not the file expected")
        made = make(source, lambda c: c in texts or keep(c))
        (OUT / name).write_bytes(made)
        print(f"{name}: {len(made) / 1e6:.2f} MB of {len(source) / 1e6:.2f}")


if __name__ == "__main__":
    main()
