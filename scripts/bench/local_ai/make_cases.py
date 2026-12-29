"""
Builds the local-AI benchmark inputs from the fictional transcripts here.

  python -I scripts/bench/local_ai/make_cases.py OUT_DIR

Writes OUT_DIR/cases.json (notes) and OUT_DIR/correction.json (the same
meetings with typical speech-recognition mishearings put in, the clean text
as the answer, and the vocabulary a user would have entered).
"""
import json
import pathlib
import re
import sys

HERE = pathlib.Path(__file__).resolve().parent

# (clean, misheard). Each occurrence of `clean` in the meeting is misheard.
MISHEARD = {
    "t1_law_intake": [
        ("Brightwater", "Bright Water"),
        ("Halvorsen", "Hal versen"),
        ("Marisol Reyes", "Mary Sol Ray as"),
        ("Marisol", "Mary Sol"),
        ("severance", "several"),
        ("EEOC", "EOC"),
        ("contingency", "contingent see"),
        ("preservation letter", "preservation letters"),
        ("OSHA", "Osha"),
        ("Indeed", "in deed"),
        ("Ferris Road", "Ferrous Road"),
        ("revoke", "re-vote"),
        ("retaliation", "retail iation"),
        ("Fairview", "fair view"),
    ],
    "t2_soap": [
        ("metformin", "met for men"),
        ("lisinopril", "listen a pril"),
        ("amlodipine", "am low the peen"),
        ("atorvastatin", "a tour of a statin"),
        ("monofilament", "mono filament"),
        ("podiatry", "poetry"),
        ("neuropathy", "new rope a thee"),
        ("A1c", "a one see"),
        ("B12", "be twelve"),
        ("lipid panel", "lip it panel"),
        ("Pierce", "Pierre's"),
        ("penicillin", "pencil in"),
    ],
    "t4_strategy_call": [
        ("Kulkarni", "cool Carney"),
        ("Delgado", "del Gato"),
        ("deposition", "the position"),
        ("Fiona Marsh", "Fiona marsh"),
        ("Harriet Owens", "Harriet owns"),
        ("Kessler", "Kestler"),
        ("meet and confer", "meat and confer"),
        ("work product", "work products"),
        ("rebuttal", "rebuttle"),
    ],
}

VOCABULARY = {
    "t1_law_intake": ["Brightwater Logistics", "Greg Halvorsen", "Marisol Reyes", "Dana", "severance", "EEOC", "OSHA", "contingency", "preservation letter", "retaliation", "Ferris Road", "Fairview", "Indeed"],
    "t2_soap": ["metformin", "lisinopril", "amlodipine", "atorvastatin", "monofilament", "podiatry", "peripheral neuropathy", "A1c", "B12", "lipid panel", "Mr. Pierce", "penicillin"],
    "t4_strategy_call": ["Delgado", "Dr. Anand Kulkarni", "Dr. Fiona Marsh", "Judge Harriet Owens", "Paul Kessler", "deposition", "meet and confer", "work product", "rebuttal", "motion to compel"],
}


def parse(path):
    meta, notes, segments = {}, [], []
    in_notes = False
    for line in path.read_text(encoding="utf-8").splitlines():
        if line.startswith("# my_notes:"):
            in_notes = True
            continue
        if line.startswith("# ") and ":" in line and not in_notes:
            key, _, value = line[2:].partition(":")
            meta[key.strip()] = value.strip()
            continue
        if line.startswith("#") and in_notes:
            text = line[1:].strip()
            if text:
                notes.append(text)
            continue
        m = re.match(r"^([MO]) (\d+):(\d\d) (.*)$", line)
        if m:
            in_notes = False
            who, mm, ss, text = m.groups()
            segments.append(["mic" if who == "M" else "system", int(mm) * 60 + int(ss), text])
    return {"title": meta["title"], "template": meta["template"], "my_notes": "\n".join(notes), "segments": segments}


def mishear(text, pairs):
    sites = 0
    for clean, wrong in pairs:
        pattern = re.compile(r"(?<!\w)" + re.escape(clean) + r"(?!\w)")
        text, n = pattern.subn(wrong, text)
        sites += n
    return text, sites


def main(out_dir):
    out = pathlib.Path(out_dir)
    out.mkdir(parents=True, exist_ok=True)
    cases = {p.stem: parse(p) for p in sorted(HERE.glob("t*.txt"))}
    (out / "cases.json").write_text(json.dumps(cases, indent=1, ensure_ascii=False), encoding="utf-8")
    correction = {}
    for case_id, pairs in MISHEARD.items():
        case = cases[case_id]
        noisy, total = [], 0
        for source, start, text in case["segments"]:
            wrong, sites = mishear(text, pairs)
            total += sites
            noisy.append([source, start, wrong])
        correction[case_id] = {
            "vocabulary": VOCABULARY[case_id],
            "segments": noisy,
            "truth": case["segments"],
            "misheard_sites": total,
        }
        print(case_id, "misheard sites:", total)
    (out / "correction.json").write_text(json.dumps(correction, indent=1, ensure_ascii=False), encoding="utf-8")
    for case_id, case in cases.items():
        chars = sum(len(s[2]) for s in case["segments"])
        words = sum(len(s[2].split()) for s in case["segments"])
        print(case_id, case["template"], len(case["segments"]), "turns", words, "words", chars, "chars")


if __name__ == "__main__":
    main(sys.argv[1])
