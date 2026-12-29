"""
Scores the local-AI benchmark (see src-tauri/src/meetings/local_ai_bench_tests.rs).

  python -I score.py speed   OUT_ROOT            llama-bench speeds per model
  python -I score.py correct OUT_ROOT INPUTS     correction pass, scored automatically
  python -I score.py notes   OUT_ROOT INPUTS     notes: citations checked; text for hand scoring

OUT_ROOT holds one folder per model (bench_cpu.json, notes.json, ...).

Correction scoring: the misheard input equals the clean text everywhere except
the planted mishearings ("sites"). So, comparing the model's output with the
clean text word by word (lowercased, punctuation ignored): a difference at a
site means that mishearing wasn't fixed; a difference anywhere else is a word
the model changed that was already right.
"""
import difflib
import json
import pathlib
import re
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from make_cases import MISHEARD  # noqa: E402

LINE = re.compile(r"^\[(\d+:\d\d(?::\d\d)?)\]\s*([^:]+):\s*(.*)$")


def stamp(seconds):
    return f"[{seconds // 60:02d}:{seconds % 60:02d}]"


def turns(segments):
    """Like transcript_lines: consecutive segments of one speaker joined."""
    out = []
    for source, start, text in segments:
        label = "You" if source == "mic" else "Others"
        if out and out[-1][1] == label:
            out[-1][2] += " " + text
        else:
            out.append([stamp(start), label, text])
    return out


def tokens(text):
    return re.findall(r"[a-z0-9]+", text.lower())


def models(root):
    return sorted(p for p in pathlib.Path(root).iterdir() if p.is_dir() and p.name != "smoke")


def speed(root):
    print(f"{'model':16} {'CPU read':>10} {'CPU write':>10} {'GPU read':>10} {'GPU write':>10}  (tokens/s, llama-bench pp512 / tg128)")
    for m in models(root):
        row = [m.name]
        for f in ("bench_cpu.json", "bench_vk.json"):
            try:
                runs = json.loads((m / f).read_text(encoding="utf-8"))
                pp = next(r["avg_ts"] for r in runs if r["n_prompt"] > 0)
                tg = next(r["avg_ts"] for r in runs if r["n_gen"] > 0)
                row += [f"{pp:.1f}", f"{tg:.1f}"]
            except Exception:
                row += ["-", "-"]
        print(f"{row[0]:16} {row[1]:>10} {row[2]:>10} {row[3]:>10} {row[4]:>10}")


def site_spans(truth_tokens, pairs):
    """Token index ranges in the clean line where a mishearing was planted."""
    spans = []
    for clean, wrong in pairs:
        c, w = tokens(clean), tokens(wrong)
        if c == w:
            continue  # case or punctuation only: not counted
        for i in range(len(truth_tokens) - len(c) + 1):
            if truth_tokens[i : i + len(c)] == c and not any(a <= i < b for a, b in spans):
                spans.append((i, i + len(c)))
    return spans


def score_line(truth, output, pairs):
    t, o = tokens(truth), tokens(output)
    spans = site_spans(t, pairs)
    unfixed, wrong = set(), 0
    for op, i1, i2, j1, j2 in difflib.SequenceMatcher(a=t, b=o, autojunk=False).get_opcodes():
        if op == "equal":
            continue
        hit = [k for k, (a, b) in enumerate(spans) if (i1 < b and i2 > a) or (i1 == i2 and a <= i1 <= b)]
        if hit:
            unfixed.update(hit)
        else:
            wrong += max(i2 - i1, j2 - j1)
    return len(spans), len(unfixed), wrong


def correct(root, inputs):
    data = json.loads((pathlib.Path(inputs) / "correction.json").read_text(encoding="utf-8"))
    print(f"{'model':16} {'case':18} {'fixed':>9} {'wrongly changed words':>22} {'lines lost':>10} {'time':>7}")
    for m in models(root):
        f = m / "correct.json"
        if not f.exists():
            continue
        result = json.loads(f.read_text(encoding="utf-8"))["cases"]
        totals = [0, 0, 0, 0, 0]
        for case_id, case in data.items():
            r = result.get(case_id)
            if not r or "error" in r:
                print(f"{m.name:16} {case_id:18} error: {r and r.get('error')}")
                continue
            got = {}
            for line in r["lines"]:
                mm = LINE.match(line)
                if mm:
                    got.setdefault(f"[{mm.group(1)}]", mm.group(3))
            sites = unfixed = wrong = lost = 0
            for when, _label, text in turns(case["truth"]):
                if when not in got:
                    lost += 1
                    continue
                s, u, w = score_line(text, got[when], MISHEARD[case_id])
                sites += s
                unfixed += u
                wrong += w
            fixed = sites - unfixed
            totals = [a + b for a, b in zip(totals, [fixed, sites, wrong, lost, r["wall_ms"]])]
            print(f"{m.name:16} {case_id:18} {fixed:>4}/{sites:<4} {wrong:>22} {lost:>10} {r['wall_ms'] / 1000:>6.0f}s")
        print(f"{m.name:16} {'TOTAL':18} {totals[0]:>4}/{totals[1]:<4} {totals[2]:>22} {totals[3]:>10} {totals[4] / 1000:>6.0f}s")


def wrong_changes(root, inputs, model, case_id):
    """Every wrongly changed word for one model and case, for reading."""
    data = json.loads((pathlib.Path(inputs) / "correction.json").read_text(encoding="utf-8"))[case_id]
    r = json.loads((pathlib.Path(root) / model / "correct.json").read_text(encoding="utf-8"))["cases"][case_id]
    got = {}
    for line in r["lines"]:
        mm = LINE.match(line)
        if mm:
            got.setdefault(f"[{mm.group(1)}]", mm.group(3))
    for when, _l, text in turns(data["truth"]):
        if when not in got:
            print(when, "LOST")
            continue
        t, o = tokens(text), tokens(got[when])
        spans = site_spans(t, MISHEARD[case_id])
        for op, i1, i2, j1, j2 in difflib.SequenceMatcher(a=t, b=o, autojunk=False).get_opcodes():
            if op == "equal":
                continue
            at_site = any((i1 < b and i2 > a) or (i1 == i2 and a <= i1 <= b) for a, b in spans)
            print(when, "site" if at_site else "WRONG", op, " ".join(t[i1:i2]), "->", " ".join(o[j1:j2]))


CITE = re.compile(r"\[(\d+:\d\d(?::\d\d)?)\]")
BULLET = re.compile(r"^\s*(?:[-*]|\d+\.)\s+(?:\[[ xX]\]\s+)?(.*)$")


def notes(root, inputs):
    cases = json.loads((pathlib.Path(inputs) / "cases.json").read_text(encoding="utf-8"))
    print(f"{'model':16} {'run':14} {'case':18} {'bullets':>7} {'cited':>6} {'bad times':>9} {'parts':>5} {'time':>6}")
    for m in models(root):
        for run in ("notes.json", "notes_forced.json"):
            f = m / run
            if not f.exists():
                continue
            result = json.loads(f.read_text(encoding="utf-8"))["cases"]
            for case_id, r in result.items():
                if "error" in r:
                    print(f"{m.name:16} {run:14} {case_id:18} error: {r['error']}")
                    continue
                valid = {t[0][1:-1] for t in turns(cases[case_id]["segments"])}
                bullets = [BULLET.match(l).group(1) for l in r["notes"].splitlines() if BULLET.match(l)]
                bullets = [b for b in bullets if b.strip() and not b.strip().lower().startswith(("not discussed", "none"))]
                cited = [b for b in bullets if CITE.search(b)]
                bad = [c for b in cited for c in CITE.findall(b) if c not in valid]
                print(f"{m.name:16} {run:14} {case_id:18} {len(bullets):>7} {len(cited):>6} {len(bad):>9} {r['windows']:>5} {r['wall_ms'] / 1000:>5.0f}s")


if __name__ == "__main__":
    cmd = sys.argv[1]
    if cmd == "speed":
        speed(sys.argv[2])
    elif cmd == "correct":
        correct(sys.argv[2], sys.argv[3])
    elif cmd == "wrong":
        wrong_changes(*sys.argv[2:6])
    elif cmd == "notes":
        notes(sys.argv[2], sys.argv[3])
