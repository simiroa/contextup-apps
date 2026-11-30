"""WER/CER of spike output against the TTS script. Usage: python score.py <truth.json> <spike stdout file>"""
import json
import re
import sys

# Whisper writes numbers as digits; the TTS script spells them. Compare like with like.
SPELLED = {
    "ninety percent": "90", "fifteen thousand dollars": "15000",
    "구십 퍼센트": "90", "삼 분기": "3분기", "천오백만": "1500만", "팔월": "8월",
}


def words(text):
    for spelled, digits in SPELLED.items():
        text = text.replace(spelled, digits)
    return re.sub(r"[^\w ]", "", text.lower()).split()


def distance(a, b):
    row = list(range(len(b) + 1))
    for i, x in enumerate(a, 1):
        new = [i]
        for j, y in enumerate(b, 1):
            new.append(min(row[j] + 1, new[j - 1] + 1, row[j - 1] + (x != y)))
        row = new
    return row[-1]


truth = json.load(open(sys.argv[1], encoding="utf-8-sig"))
out = open(sys.argv[2], encoding="utf-8-sig", errors="replace").read()
segments = [(float(a), float(b), t) for a, b, t in re.findall(r"\[\s*([\d.]+) -->\s*([\d.]+)\] nsp=[\d.]+ (.*)", out)]
ref = words(" ".join(t["text"] for t in truth))
hyp = words(" ".join(s[2] for s in segments))
ref_chars, hyp_chars = "".join(ref), "".join(hyp)
print(f"WER {distance(ref, hyp)}/{len(ref)} = {100 * distance(ref, hyp) / len(ref):.1f}%  "
      f"CER {distance(ref_chars, hyp_chars)}/{len(ref_chars)} = {100 * distance(ref_chars, hyp_chars) / len(ref_chars):.1f}%")
# Sentence boundaries: whisper's segment ends against the spoken sentence ends.
errors = []
for t in truth:
    nearest = min((s[1] for s in segments), key=lambda e: abs(e - t["end"]), default=0)
    errors.append(nearest - t["end"])
print(f"segment end minus spoken sentence end: mean {sum(errors) / len(errors):+.2f} s, worst {max(errors, key=abs):+.2f} s")
