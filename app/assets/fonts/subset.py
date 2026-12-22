#!/usr/bin/env python3
"""Kataloglarda geçen karakterler için Noto yedek fontlarını üretir.

Kaynak fontlar /usr/share/fonts altındadır; betik fontTools ister.
Çalıştırma: python subset.py
"""

from io import BytesIO
from pathlib import Path
import tomllib

from fontTools import subset
from fontTools.ttLib import TTFont, TTCollection
from fontTools.varLib.instancer import instantiateVariableFont

HERE = Path(__file__).resolve().parent
LANG = HERE.parent / "lang"
NOTO = Path("/usr/share/fonts/google-noto-vf")
CJK_TTC = Path("/usr/share/fonts/google-noto-sans-cjk-vf-fonts/NotoSansCJK-VF.ttc")

CODES = ["zh", "hi", "es", "ar", "fr", "bn", "pt", "ru", "id"]
NAMES = [
    "English",
    "中文",
    "हिन्दी",
    "Español",
    "العربية",
    "Français",
    "বাংলা",
    "Português",
    "Русский",
    "Bahasa Indonesia",
    "Türkçe",
]
WEIGHTS = [("Medium", 500), ("Bold", 700)]


def all_characters() -> set[str]:
    chars = set("".join(NAMES))
    for code in CODES:
        with open(LANG / f"{code}.toml", "rb") as file:
            catalog = tomllib.load(file)
        for value in catalog.values():
            chars.update(value)
    chars.discard("\n")
    return chars


def cmap(path: Path, font_number: int | None = None) -> set[int]:
    font = TTFont(path, fontNumber=font_number) if font_number else TTFont(path)
    return set(font.getBestCmap())


def in_ranges(code: int, ranges: list[tuple[int, int]]) -> bool:
    return any(start <= code <= end for start, end in ranges)


ARABIC = [(0x0600, 0x06FF), (0x0750, 0x077F), (0x08A0, 0x08FF)]
DEVANAGARI = [(0x0900, 0x097F), (0x1CD0, 0x1CFF)]
BENGALI = [(0x0980, 0x09FF)]
CJK = [(0x2E80, 0x9FFF), (0x3000, 0x303F), (0xF900, 0xFAFF), (0xFF00, 0xFFEF)]


def cjk_sc_index() -> int:
    collection = TTCollection(CJK_TTC)
    for index, font in enumerate(collection.fonts):
        if font["name"].getDebugName(1) == "Noto Sans CJK SC":
            return index
    raise SystemExit("Noto Sans CJK SC bulunamadı")


def subset_font(source: Path, numbers: set[int], weight: int, out: Path, face: int | None):
    font = TTFont(source, fontNumber=face) if face is not None else TTFont(source)
    options = subset.Options()
    options.layout_features = ["*"]
    options.hinting = False
    options.glyph_names = False
    subsetter = subset.Subsetter(options=options)
    subsetter.populate(unicodes=sorted(numbers))
    subsetter.subset(font)
    if "fvar" in font:
        # Alt kümelenmiş fontu yeniden yüklemek CFF2 değişken tablolarını tazeler.
        buffer = BytesIO()
        font.save(buffer)
        buffer.seek(0)
        font = instantiateVariableFont(TTFont(buffer), {"wght": weight}, inplace=True)
    font.save(out)


def main():
    chars = all_characters()
    archivo = cmap(HERE / "Archivo-Medium.ttf")
    missing = sorted(ord(c) for c in chars if ord(c) not in archivo)

    sans_cmap = cmap(NOTO / "NotoSans[wght].ttf")
    sans = set(range(0x0400, 0x0500)) | {
        code
        for code in missing
        if code in sans_cmap
        and not in_ranges(code, ARABIC + DEVANAGARI + BENGALI + CJK)
    }

    def script(ranges, cmap_path):
        supported = cmap(cmap_path)
        return {code for code in missing if in_ranges(code, ranges) and code in supported}

    arabic = script(ARABIC, NOTO / "NotoSansArabic[wght].ttf")
    devanagari = script(DEVANAGARI, NOTO / "NotoSansDevanagari[wght].ttf")
    bengali = script(BENGALI, NOTO / "NotoSansBengali[wght].ttf")
    face = cjk_sc_index()
    cjk = {code for code in missing if in_ranges(code, CJK) and code in cmap(CJK_TTC, face)}

    jobs = [
        ("NotoSans", NOTO / "NotoSans[wght].ttf", sans, None, "ttf"),
        ("NotoSansArabic", NOTO / "NotoSansArabic[wght].ttf", arabic, None, "ttf"),
        ("NotoSansDevanagari", NOTO / "NotoSansDevanagari[wght].ttf", devanagari, None, "ttf"),
        ("NotoSansBengali", NOTO / "NotoSansBengali[wght].ttf", bengali, None, "ttf"),
        ("NotoSansCJK", CJK_TTC, cjk, face, "otf"),
    ]
    for name, source, numbers, face_number, extension in jobs:
        for style, weight in WEIGHTS:
            out = HERE / f"{name}-{style}.{extension}"
            subset_font(source, numbers, weight, out, face_number)
            print(f"{out.name}: {out.stat().st_size} bytes, {len(numbers)} chars")


if __name__ == "__main__":
    main()
