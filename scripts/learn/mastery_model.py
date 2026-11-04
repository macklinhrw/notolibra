"""Learn's proposed skill measurement (docs/learn-course-design.md, section 3).

Prints the doc's tables: how often a learner is judged mastered or passed by
their true rate of right answers (the bar's error rates), the evidence a
clean or nearly clean record needs, the worked cases, and placement credit.
Run with any Python that has NumPy:

    python3 scripts/learn/mastery_model.py

The model: a skill's proficiency p is how fully the learner has the skill.
An answer with grade g (0 to 1), guess rate c (1/k for k-option multiple
choice, else 0), slip rate s and weight w is right with chance
q = c + (1 - c - s) p, so even a learner with the skill (p = 1) misses a
share s of questions (docs/research/learn-zpd-and-probing.md, principle 9).
The right part g and wrong part 1 - g update a uniform prior by their
weights. The estimate is the posterior mean, the low end its 20th
percentile. Evidence is taken newest first, by occasion, up to a full
measure; the occasion that crosses it counts at the fraction that fits.
An assignment attempt's criteria on one skill are a testlet (Wainer & Kiely
1987; Sireci, Thissen & Wainer 1991): they count together for at most
ASSIGNMENT_CAP item-equivalents.
"""

from math import comb

import numpy as np

GRID = np.linspace(0.0, 1.0, 2001)
LOW_PERCENTILE = 0.2
FULL_MEASURE = 15.0
PASS_BAR = 0.6
MASTERY_BAR = 0.8
SLIP_WRITTEN = 0.1  # written answers, code, rubric criteria
SLIP_CHOICE = 0.05  # multiple choice
ASSIGNMENT_CAP = 3.0  # item-equivalents one assignment attempt gives one skill


def answer(grade=1.0, chance=0.0, slip=SLIP_WRITTEN, difficulty=3, weight=1.0):
    """One piece of evidence: (grade, chance, slip, right weight, wrong weight)."""
    return (grade, chance, slip, weight * difficulty / 3, weight * (6 - difficulty) / 3)


def written(n, grade=1.0, weight=1.0):
    return [answer(grade, weight=weight)] * n


def choice(n, grade=1.0, options=4):
    return [answer(grade, chance=1 / options, slip=SLIP_CHOICE)] * n


def assignment(met, missed=0, cap=ASSIGNMENT_CAP):
    """One attempt's rubric criteria on one skill, as a testlet: graded from
    one piece of work, they aren't independent, so together they count for at
    most `cap` item-equivalents, scaled evenly so the share met is kept."""
    n = met + missed
    weight = min(1.0, cap / n) if n else 1.0
    return written(met, weight=weight) + written(missed, 0.0, weight=weight)


def estimate(evidence):
    """The posterior mean and its low end (20th percentile)."""
    log_p = np.zeros_like(GRID)
    for grade, chance, slip, right_w, wrong_w in evidence:
        q = np.clip(chance + (1 - chance - slip) * GRID, 1e-12, 1 - 1e-12)
        log_p += grade * right_w * np.log(q) + (1 - grade) * wrong_w * np.log(1 - q)
    p = np.exp(log_p - log_p.max())
    p /= p.sum()
    low = GRID[np.searchsorted(np.cumsum(p), LOW_PERCENTILE)]
    return float((GRID * p).sum()), float(low)


def newest_full_measure(occasions, full=FULL_MEASURE):
    """Occasions oldest first; keep the newest up to `full` item-equivalents."""
    kept, total = [], 0.0
    for occasion in reversed(occasions):
        size = sum(max(r, w) for *_, r, w in occasion)
        fraction = min(1.0, (full - total) / size) if size else 1.0
        if fraction <= 0:
            break
        kept += [(g, c, s, r * fraction, w * fraction) for g, c, s, r, w in occasion]
        total += size * fraction
    return kept


def judged(rate, n, bar):
    """Chance that n written answers from a learner right at `rate` reach `bar`."""
    return sum(
        comb(n, k) * rate**k * (1 - rate) ** (n - k)
        for k in range(n + 1)
        if estimate(written(k) + written(n - k, 0.0))[1] >= bar
    )


def needed_right(n, bar):
    return next((k for k in range(n + 1) if estimate(written(k) + written(n - k, 0.0))[1] >= bar), None)


def main():
    rates = (0.6, 0.7, 0.8, 0.85, 0.9, 0.95)
    n = int(FULL_MEASURE)
    print(f"Judged on a full measure of {n} written answers, by the learner's true rate of right answers")
    print("rate   mastered   passed")
    for r in rates:
        print(f"{r:<6} {judged(r, n, MASTERY_BAR):>8.2f}   {judged(r, n, PASS_BAR):>6.2f}")

    print("\nRight answers needed among n written answers (mastered / passed)")
    for m in (3, 5, 7, 10, 12, 15):
        print(f"n={m:<3} {needed_right(m, MASTERY_BAR)} / {needed_right(m, PASS_BAR)}")

    failed_quiz = written(2) + written(3, 0.0)
    cases = [
        ("Two multiple-choice answers right", [choice(2)]),
        ("Four multiple-choice right", [choice(4)]),
        ("Two written answers right", [written(2)]),
        ("An assignment: four criteria met", [assignment(4)]),
        ("That assignment, then three written answers right", [assignment(4), written(3)]),
        ("That assignment, then its redo (four met)", [assignment(4), assignment(4)]),
        ("Assignment, redo, then a clean re-check of 4", [assignment(4), assignment(4), written(4)]),
        ("Nine of ten written right", [written(9) + written(1, 0.0)]),
        ("A failed quiz (2 of 5), then a clean re-check of 4", [failed_quiz, written(4)]),
        ("A failed quiz, then an assignment (6 criteria met)", [failed_quiz, assignment(6)]),
        ("A failed quiz, then that assignment and a clean re-check of 4", [failed_quiz, assignment(6), written(4)]),
        ("A failed quiz, then three clean re-checks of 4", [failed_quiz, written(4), written(4), written(4)]),
        ("A long clean record, then one wrong answer", [written(4)] * 4 + [written(1, 0.0)]),
        ("A long clean record, then two wrong of four", [written(4)] * 4 + [written(2) + written(2, 0.0)]),
    ]
    print(f"\nCases (full measure {FULL_MEASURE:g}, passed at {PASS_BAR}, mastered at {MASTERY_BAR})")
    for name, occasions in cases:
        mean, low = estimate(newest_full_measure(occasions))
        print(f"{name}: estimate {mean:.2f}, low end {low:.3f}, passed {low >= PASS_BAR}, mastered {low >= MASTERY_BAR}")

    print("\nPlacement credit: right written answers on a skill, as evidence on what it requires")
    for k in (2, 4, 6, 8):
        half = estimate(written(k, weight=0.5))
        quarter = estimate(written(k, weight=0.25))
        print(f"{k} right: prerequisite (half) estimate {half[0]:.2f}, low {half[1]:.2f}; "
              f"one further (quarter) estimate {quarter[0]:.2f}, low {quarter[1]:.2f}")


if __name__ == "__main__":
    main()
