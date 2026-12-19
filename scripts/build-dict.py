"""Build the bundled English-Chinese dictionary from ECDICT's ecdict.csv.

Usage: python -I scripts/build-dict.py <ecdict.csv> <out.tsv>
(scripts/fetch-dict.ps1 downloads the pinned csv and calls this.)

Kept: words with a frequency rank, an exam tag, a Collins star or an Oxford
3000 mark (~58k), plus 2-3 word phrases made only of such words; inflected
forms of kept words (went, mice, better) point at their base word.

Output: UTF-8 lines sorted by key (byte order), one entry per key:
    key \t word \t phonetic \t lemma \t senses
  key      lowercase lookup key
  lemma    "base:forms" for an inflected form (forms from p d i 3 r t s), else empty
  senses   sense \x1f sense ...; sense = tag \x1e text, tag "n." / "[医]" / ""
"""
import csv
import re
import sys

csv.field_size_limit(10**8)

KEY_RE = re.compile(r"[a-z][a-z'\- ]*")
POS_RE = re.compile(r"^([a-z]+\.)\s*(.*)$")
TAG_RE = re.compile(r"^(\[[^\]\s]{1,4}\])\s*(.*)$")
POS_MAP = {"a.": "adj.", "ad.": "adv.", "int.": "interj."}
FORMS = "pdi3rts"
# Rows whose whole translation only says "<base>的过去式" and the like.
FORM_ONLY_RE = re.compile(r"^[A-Za-z\-' ]+的(过去式|过去分词|现在分词|第三人称单数|复数|比较级|最高级)[^\n]*$")


def rank(r):
    v = [int(x) for x in (r["bnc"], r["frq"]) if x.strip().isdigit() and int(x) > 0]
    return min(v) if v else 0


def is_core(r):
    return (rank(r) > 0 or r["tag"].strip() or r["collins"].strip() not in ("", "0")
            or r["oxford"].strip() == "1")


def phonetic(p):
    p = p.strip()
    if not p:
        return ""
    if re.search(r"[\u4e00-\u9fff\uff08\uff09\uff0c\uff1b?@=]", p):
        return ""
    # ECDICT writes some IPA letters as look-alikes, and stress / length in ASCII.
    for a, b in (("\u04d9", "\u0259"), ("\u0454", "\u025b"), ("\u03b5", "\u025b"), ("^", "\u028c"),
                 ("'", "\u02c8"), ("\u00b4", "\u02c8"), ("\u02ca", "\u02c8"), (":", "\u02d0")):
        p = p.replace(a, b)
    return p


FORM_NOTE_RE = re.compile(r"\s*[(（]\s*[A-Za-z\-' ]+的[^)）]*(式|分词|单数|复数|比较级|最高级)[^)）]*[)）]")
JUNK_RE = re.compile(r"DOS(内部|外部)?命令|也可用于")


def meanings(text, seen):
    """Meanings of one line joined with "；", minus those already in `seen`."""
    # "使展开( deploy的过去式和过去分词 )": the note in the UI already says so.
    text = FORM_NOTE_RE.sub("", text).strip().strip(";,；，").strip()
    out = []
    for p in re.split(r"\s*[;,；，]\s*", text):
        if p and p not in seen and not JUNK_RE.search(p):
            seen.add(p)
            out.append(p)
    return "；".join(out)


def senses(translation):
    out = []
    seen = set()
    for line in re.split(r"\\r\\n|\\n|\\r", translation):
        line = line.strip()
        if not line or line.startswith("[网络]"):
            continue
        tag, text = "", line
        m = POS_RE.match(line)
        if m:
            tag, text = POS_MAP.get(m.group(1), m.group(1)), m.group(2)
        else:
            m = TAG_RE.match(line)
            if m:
                tag, text = m.group(1), m.group(2)
        text = meanings(text, seen)
        if text:
            out.append(tag + "\x1e" + text)
    return "\x1f".join(out)


def clean(s):
    return s.replace("\t", " ").replace("\x1e", " ").replace("\x1f", " ").strip()


def main():
    src, dst = sys.argv[1], sys.argv[2]
    rows = [r for r in csv.DictReader(open(src, encoding="utf-8", newline="")) if r["translation"].strip()]
    core = [r for r in rows if " " not in r["word"] and is_core(r)]
    core_keys = {r["word"].lower() for r in core}
    phrases = [r for r in rows if " " in r["word"]
               and 2 <= len(r["word"].split()) <= 3
               and all(t.lower() in core_keys for t in r["word"].split())]

    entries = {}  # key -> (score, line fields)

    def put(r, lemma, score):
        key = re.sub(r"\s+", " ", r["word"].strip().lower())
        if not KEY_RE.fullmatch(key):
            return
        sense = senses(clean(r["translation"]))
        if lemma and FORM_ONLY_RE.match(r["translation"].strip()):
            sense = ""
        if not sense and not lemma:
            return
        # Prefer the all-lowercase spelling ("bank" over "Bank"), then the better rank.
        s = (r["word"] != r["word"].lower(), score)
        old = entries.get(key)
        if old is None or s < old[0]:
            entries[key] = (s, [key, clean(r["word"]), phonetic(clean(r["phonetic"])), lemma, sense])

    for r in core:
        lemma = ""
        ex = dict(p.split(":", 1) for p in r["exchange"].split("/") if ":" in p)
        if "0" in ex and ex["0"].lower() in core_keys and ex["0"].lower() != r["word"].lower():
            form = "".join(f for f in FORMS if f in ex.get("1", ""))
            if form:
                lemma = f"{ex['0'].lower()}:{form}"
        put(r, lemma, rank(r) or 10**6)
    for r in phrases:
        put(r, "", 10**7)

    # Inflected forms of kept words that are not entries themselves.
    for r in core:
        base = r["word"].lower()
        if base not in entries:
            continue
        for part in r["exchange"].split("/"):
            if ":" not in part:
                continue
            form, word = part.split(":", 1)
            key = word.strip().lower()
            if form in FORMS and key and key != base and key not in entries and KEY_RE.fullmatch(key):
                entries[key] = ((True, 10**8), [key, key, "", f"{base}:{form}", ""])

    lines = sorted("\t".join(v[1]) for v in entries.values())
    with open(dst, "w", encoding="utf-8", newline="\n") as f:
        for line in lines:
            f.write(line + "\n")
    print(f"{len(lines)} entries -> {dst}")


if __name__ == "__main__":
    main()
