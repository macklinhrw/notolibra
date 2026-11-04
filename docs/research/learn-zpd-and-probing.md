# Learn: the zone of proximal development, and finding a learner's edge by questions

Research for the Learn applet's tutor, placement and reassessment ([Learn: lessons shaped like courses](../learn-course-design.md), sections 3–5). Written November 2, 2026.

Macklin asked what two ideas are worth as guiding principles for Learn, judged from the research rather than copied from the skills that use them:

1. **The zone of proximal development** (ZPD), and the ideas that travel with it: scaffolding, contingent tutoring (help that depends on the learner's last move) and fading (withdrawing help as the learner improves).
2. **Probing:** "binary search to find the learner's edge of knowledge through questions", that is, choosing each question so as to find quickly where a learner's knowledge stops.

His instruction: "When it comes to skill try not to copy content, form our own ideas: what we are after is judging guiding principles and general methodology." Later the same day: base the doc on peer-reviewed papers and scholarly books, read in the original wherever reachable, with design, sample, effect sizes and limits, and include the later papers that tested the classics.

**How to read the evidence labels.** Each source is tagged by what kind of evidence it is: *theory* (an argument, no new data), *observational* (watching what happens, no comparison groups), *experiment* (random assignment to conditions), *replication* (an experiment repeated to test an earlier one), *review* (a reading of many studies), *meta-analysis* (a review that pools effect sizes statistically), *simulation* and *proof* (mathematics). An **effect size** *d* or *g* is the difference between groups in standard deviations: 0.2 is small, 0.5 medium, 0.8 large by Cohen's convention, though in education 0.2 is already a sizeable real-world effect. A **Bayes factor** (BF) for the null of 17.9 means the data are about 18 times likelier if there is no effect than if there is one.

## 1. The question and a short answer

**What holds up.**

- **Vygotsky's ZPD is a measurement idea, not a teaching recipe.** He defined it as the distance between what a child does alone and what the same child does with help, and used it to diagnose which abilities are maturing and to predict who will benefit from instruction ([Vygotsky 1934/1987, ch. 6](#sources)). He gave no procedure for how to help ([Chaiklin 2003](#sources)). The part worth keeping for Learn is the measurement: assisted and unaided performance tell you different things, and help only works within what the learner can already understand.
- **Feedback at each step of a task works.** Across randomised experiments in STEM subjects, human tutors raised test scores by *d* = 0.79 and step-based tutoring systems by *d* = 0.76 over no tutoring; finer-grained dialogue about each step added little on average ([VanLehn 2011](#sources), a single-author review that its author says falls short of meta-analysis standards).
- **Scaffolding while a learner works on a problem helps**, by *g* = 0.46 across 144 studies of computer-based scaffolding in STEM ([Belland et al. 2017](#sources)).
- **Effortful retrieval, spacing and interleaving work in real classrooms** (*g* = 0.37, 0.20 and 0.40 across 53 classroom studies), but only when the learner can actually carry out the retrieval ([Ruitenburg et al. 2026](#sources); [Bjork & Bjork 2011](#sources)). Interleaving in particular helps learners tell apart categories that are easily confused, with the contrasting items close together; for word learning, blocking won ([Brunmair & Richter 2019](#sources)).
- **How much help to give depends on what the learner already knows.** Across 60 experiments, low-prior-knowledge learners learned more with high assistance (*d* = 0.51) and high-prior-knowledge learners learned more with low assistance (*d* = −0.43). The two sides are unequal: help gained novices more than it cost experts, so when in doubt, give it ([Tetzlaff et al. 2025](#sources)).
- **Adaptive questioning is very efficient when it is probabilistic.** Adaptive tests reach the same reliability with about half the questions of fixed tests ([Weiss 1982](#sources)); ALEKS places students over 314 skills with at most 29 questions ([Doble et al. 2019](#sources)). Both keep a probability over what the learner knows and ask where the answer is most uncertain.

**What doesn't.**

- **"Teach in the ZPD: just beyond the learner, challenging but not frustrating"** is the popular reading, not Vygotsky's ([Chaiklin 2003](#sources)).
- **The contingency rule** ("more help after failure, less after success") rested on one experiment with 8 children per condition ([Wood, Wood & Middleton 1978](#sources)). A preregistered direct replication with 285 children found no benefit (BF = 17.9 for no effect) ([Smit et al. 2025](#sources)).
- **Fading as the active ingredient.** Scaffolds that faded or adapted to performance did no better than scaffolds that stayed the same (*g* = 0.62 on 12 fading outcomes against 0.45 on 216 unchanging ones, not a significant difference) ([Belland et al. 2017](#sources)). What the evidence supports is matching help to prior knowledge, not a fading schedule.
- **"People learn best at 85% success"** comes from a theorem about machine-learning algorithms on yes/no classification. Its authors say no one has tested it on human learning ([Wilson et al. 2019](#sources)).
- **Binary search as a procedure** breaks on real learners. It assumes one line of difficulty, answers that are never wrong by accident, and a learner who doesn't change while being tested. None holds: skills branch, guesses and slips are common (ALEKS students answered items well inside their mastered set right only about 80% of the time), and testing itself is learning ([Falmagne et al. 1990](#sources); [Doble et al. 2019](#sources)). The fields that solved this (adaptive testing, knowledge space theory, noisy bisection) all replaced the yes/no tree with a probability.

**What Learn should do.** The November 2 design already has the right core (a probability per skill, guess rates, a cautious bar, assisted evidence discounted). Five changes follow from the research ([section 5](#5-what-this-means-for-learn-course-designmd)):

1. **Account for slips.** Under the proposed bar a learner who truly answers 90% of fresh questions right is judged mastered in only 35% of full measures. Either model a slip rate or set the bar from measured slip rates.
2. **Placement as a probabilistic search, not a binary one:** ask next where the pass/not-pass decision is most uncertain and most consequential, stop when every decision near the edge is safe, and never descend on one wrong answer.
3. **Placement needs its own status.** Two right answers on a top skill leave its prerequisites at a low end of 0.45, so "prerequisites aren't asked about" leaves them undecided rather than placed.
4. **Set help by the skill's measured level and its kind, not by the last answer, and lean towards giving it:** worked examples early for weak procedural skills; for concepts, a first attempt that the explanation then works from; problems first for strong skills; hints-only only where the goal is doing it alone.
5. **Treat the hint ladder as a hypothesis Learn tests on itself**, not an established rule: record which help preceded each unaided success.

## 2. What the research says

### 2.1 Vygotsky's zone of proximal development

**Source.** Vygotsky, *Thinking and Speech*, ch. 6 (1934; Minick's translation in *Collected Works* vol. 1, 1987), read in full on [marxists.org](https://www.marxists.org/archive/vygotsky/works/words/ch06.htm). The famous one-line definition is from *Mind in Society* (1978, p. 86): "the distance between the actual developmental level as determined by independent problem solving and the level of potential development as determined through problem solving under adult guidance or in collaboration with more capable peers". I could not reach the 1978 book; the quotation is checked against [Chaiklin 2003](#sources) and [van de Pol et al. 2010](#sources), which quote it identically. *Evidence type: theory, with reports of his laboratory's studies whose data are not available in English.*

**What it says.**

- **It starts from measurement.** Testing what a child solves alone measures only "what has already matured"; the psychologist must also consider functions "in the process of maturing". His example: two children with a mental age of eight. With "demonstration, leading questions, and … the initial elements of the task's solution", one solves problems typical of a twelve-year-old, the other of a nine-year-old. Their zones are 4 and 1, and the zone "has more significance for the dynamics of intellectual development and for the success of instruction than does the actual level of development."
- **Help has a ceiling.** A learner "can imitate only what lies within the zone of his own intellectual potential": a demonstration of a differential equation does nothing for someone who doesn't know higher mathematics. "Imitation" in his technical sense requires understanding.
- **Instruction has two thresholds.** Teaching must lie between a lower threshold (the learner can follow it) and an upper one (beyond it, help no longer helps); "what the child is able to do in collaboration today he will be able to do independently tomorrow."
- **It is about development, not any skill.** He distinguishes instruction "directed toward [the child's] full development" from "instruction in specialized, technical skills such as typing or riding a bicycle".

**How it is used.** Mostly as "teach at the level just beyond the learner". That reading takes the zone as a property of a task or a learner and turns a diagnostic into a pacing rule.

**Judgement.** Vygotsky's quantitative claims (zone size predicting school success better than IQ) rest on studies summarised by others, not data we can check. As a teaching rule the ZPD is underspecified by its author. What transfers to Learn is narrower and sound: (a) **assisted performance is evidence of something different from unaided performance**, worth recording separately; (b) **help works only within what the learner can already understand**, the same claim [Wood, Bruner & Ross (1976)](#sources) and [Bjork & Bjork (2011)](#sources) make independently.

### 2.2 Chaiklin (2003): the critique of the popular reading

**Source.** Chaiklin, "The zone of proximal development in Vygotsky's analysis of learning and instruction", in Kozulin et al. (eds.), *Vygotsky's Educational Theory in Cultural Context*, Cambridge University Press, pp. 39–64. *Evidence type: theory (a close reading of all eight texts in which Vygotsky used the term).* I read the full text from an unofficial repost; cite the Cambridge edition.

**What it says.** The "common interpretation" rests on three assumptions Vygotsky did not make:

- **Generality:** that a zone exists for any skill. Vygotsky tied it to development across age periods, not to tasks.
- **Assistance:** that the point is a more competent helper. Vygotsky took it as "well known" that people do more with help; his interest was in what that says about maturing functions.
- **Potential:** that the zone is a property of the learner where learning is easiest and most enjoyable. He never claimed it was enjoyable.

Chaiklin also notes that Vygotsky gave "no principled sequence" of help and no account of how to read responses to different kinds of help. He recommends keeping "zone of proximal development" for Vygotsky's phenomenon and using terms like "assisted instruction" or "scaffolding" for teaching a specific skill.

**Judgement.** Convincing as textual scholarship. For Learn, which teaches specific skills to an adult, the strict ZPD doesn't apply; what we mean is "the learner's edge in a skill graph". Saying so keeps us from importing claims the concept never had. The popular reading is still current: the 2025 expertise-reversal meta-analysis ([§2.11](#211-the-expertise-reversal-effect)) introduces the ZPD as a zone where "optimal learning occurs when task difficulty is matched to learner expertise", which is Chaiklin's "potential assumption".

### 2.3 Scaffolding: Wood, Bruner & Ross (1976)

**Source.** Wood, Bruner & Ross, "The role of tutoring in problem solving", *Journal of Child Psychology and Psychiatry* 17(2), 89–100, [doi:10.1111/j.1469-7610.1976.tb00381.x](https://doi.org/10.1111/j.1469-7610.1976.tb00381.x). *Evidence type: observational; no comparison groups.*

**Design.** 30 children aged 3, 4 and 5 (10 per age), one tutor, building a pyramid from 21 interlocking blocks. The tutor followed rules agreed in advance: let the child do as much as possible, instruct verbally first, intervene more directly only after the child failed to follow.

**Findings.**

- **The tutor kept her own rules 86% of the time** (478 opportunities). When she broke them it was mostly to give more help after a child had failed several times: she "appeared to be changing the rules to take account of larger segments of behaviour".
- **Six functions** of the tutor: recruiting interest, reducing the task's degrees of freedom, keeping direction, marking critical features, controlling frustration, and demonstrating.
- **"Comprehension of the solution must precede production":** children only imitated acts they could already nearly do.
- **The middle phase of learning is the hardest to tutor**, because the learner's "try it and see" behaviour is hardest to interpret; the tutor needs a theory of the task and a theory of the learner.

**How it is used.** As the origin of "scaffolding" and, through it, of contingent help and fading. The paper itself never mentions Vygotsky, the ZPD or fading (I searched the full text). The link to the ZPD was made later by Cazden (1979), as [van de Pol et al. (2010)](#sources) record.

**Judgement.** A careful description of one tutor with young children on one task. It names useful functions; it does not show that any of them causes learning.

### 2.4 Contingent tutoring: Wood, Wood & Middleton (1978) and its replication (2025)

**The original.** Wood, Wood & Middleton, "An experimental evaluation of four face-to-face teaching strategies", *International Journal of Behavioral Development* 1(2), 131–147, [doi:10.1177/016502547800100203](https://doi.org/10.1177/016502547800100203). *Evidence type: experiment.* I could not reach it; its details below come from the replication, which reconstructs it. 32 children aged 3–4, 8 per condition, one tutor, the same block task. Four conditions: demonstration only, verbal only, "swing" (switching between encouragement and full demonstration), and contingent, governed by the rule "If the child succeeds, when next intervening offer less help. If the child fails, when next intervening take over more control" (p. 133). Contingently taught children did much better working alone afterwards; the replication's authors reconstruct effect sizes of *d* = 3.25 to 5.69 between the contingent and other conditions.

**The replication.** Smit, de Kleijn, Wicherts & van de Pol, "What it takes to tutor: A preregistered direct replication of the scaffolding experimental study by D. Wood et al. (1978)", *Journal of Educational Psychology* 117 (2025), 1313–1329, [doi:10.1037/edu0000965](https://doi.org/10.1037/edu0000965) ([Tilburg repository](https://research.tilburguniversity.edu/en/publications/7e25ec6d-a252-49b0-8059-7003e4f2ddcc)). *Evidence type: preregistered direct replication (experiment).* Read in full.

- **Design:** 285 three-year-olds in the Netherlands, randomly assigned (69–74 per condition), four trained tutors, 26 locations, the same blocks and instructions, coders blind to condition, hypotheses and analysis scripts registered in advance.
- **The teaching was replicated:** tutors applied the contingency rule correctly in 68.9% of 1,278 interventions, against 70% in 1978; instruction times matched.
- **The learning effect was not:** children's correct unaided moves did not differ by condition, *F*(3, 281) = 0.97, *p* = .41, with strong evidence for no difference (BF = 17.9); contingent versus the rest, *t*(281) = −0.26. How accurately a tutor followed the rule didn't predict the child's outcome either (*r* = .05).
- **The authors' reading:** the rule as operationalised in 1978 "does not lead to better outcomes than the other three instructional strategies". They question whether more help after failure is always right, whether the five levels of help really form a ladder, and when failure begins; children sometimes sought help the tutor's goal didn't want to give. They quote Wood himself in 2002: one cannot say ahead of time "how long you should leave a particular learner to struggle before you provide any help".
- **Limits:** three-year-olds, one construction task, an immediate posttest, a different country and decade. Two earlier conceptual replications with older children found benefits (Pratt & Savoy-Levine 1998, 8 children per condition, long division; Murphy & Messer 2000, 122 children, balance beam), both with small samples.

**Judgement.** This is the strongest single piece of evidence in this doc, and it cuts against the most quoted form of contingent tutoring. It doesn't show that adapting help is useless; it shows the mechanical rule isn't the active ingredient. For Learn: adapt help, but don't build on the ladder as if it were proven.

### 2.5 van de Pol, Volman & Beishuizen (2010): what scaffolding research has found

**Source.** "Scaffolding in teacher–student interaction: A decade of research", *Educational Psychology Review* 22, 271–296, [doi:10.1007/s10648-010-9127-6](https://doi.org/10.1007/s10648-010-9127-6). *Evidence type: systematic review (not a meta-analysis).* Read in full.

- **Corpus:** journal articles 1998–2009 on face-to-face scaffolding in primary and secondary school: 66 articles, of which 27 theoretical, 26 descriptive, **8 effectiveness studies** and 1 meta-analysis.
- **Definition:** scaffolding needs **contingency** (support adapted to the student, which requires diagnosis first), **fading** (support withdrawn over time) and **transfer of responsibility** (the student takes the task over). Support without these is just help.
- **Contingency is rare in real classrooms.** Descriptive studies found scaffolding "scarce"; one teacher did not adjust his questions to whether answers were right, wrong or partly right; transfer of responsibility "hardly occurred" in a science study. Teachers with 30 pupils can't diagnose each.
- **Effectiveness evidence is thin:** a handful of small one-to-one studies on simple tasks. One within-subjects study (Chi et al. 2001, 11 tutors) found that more interactive tutoring drew out more of what students understood, letting tutors diagnose better, and improved transfer.

**Judgement.** The concept is well defined; the evidence that contingent scaffolding causes learning was already thin in 2010 and is weaker after 2025. The review's most useful point for Learn is that **contingency depends on diagnosis**, which human teachers rarely have the bandwidth for and a one-to-one tutor does.

### 2.6 Computer-based scaffolding and fading: Belland et al. (2017)

**Source.** Belland, Walker, Kim & Lefler, "Synthesizing results from empirical research on computer-based scaffolding in STEM education: A meta-analysis", *Review of Educational Research* 87(2), 309–344, [doi:10.3102/0034654316670999](https://doi.org/10.3102/0034654316670999). *Evidence type: meta-analysis (random effects).* Read in full (downloaded by Macklin), including the subgroup figures.

- **Corpus:** studies published 1993–2014 in which learners worked on **ill-structured** STEM problems (several solution paths, uncertain features or several criteria for success) and received scaffolding in the sense of Wood, Bruner & Ross *while working*; support given before the problem did not count. Every study had a control group that got instruction without scaffolding. **144 studies, 333 outcomes**, primary school to adult; 181 outcomes from randomised studies, 54 from randomised groups, 98 quasi-experimental. Two coders per study, then consensus.
- **Overall:** *g* = 0.46 on cognitive outcomes (*z* = 18.19), with moderate-to-high heterogeneity (*Q* = 1096.96, *I*² = 69.7%). No sign of publication bias (funnel plot, Egger's test, trim and fill). Randomised studies gave *g* = 0.40, quasi-experiments 0.56.
- **Fading and adapting made no measurable difference.** Only 16.5% of outcomes involved any change in the scaffold over time, mostly in intelligent tutoring systems. Change: fading *g* = 0.62 (12 outcomes), adding help 0.46 (62), both 0.50 (43), no change 0.45 (216). The basis of change: adapted to performance 0.47 (63), chosen by the learner 0.45 (41), on a fixed schedule 0.62 (13), none 0.45 (216). None of these differences was significant. The authors' own pilot meta-analysis (2015) had found the opposite (no fading did better). They suggest "fading as defined in the scaffolding literature" may not be necessary, and that the small numbers of fading studies leave wide intervals.
- **Other moderators:** conceptual (*g* = 0.48, 227 outcomes), strategic (0.44) and metacognitive (0.42) scaffolds all helped, without significant differences; motivation scaffolds (3 outcomes) were not distinguishable from zero. Generic and content-specific scaffolds did equally well (0.48 and 0.46). Effects were larger on principle-level than concept-level tests, and smaller for under-performing learners (0.28, 18 outcomes) than for typical ones (0.48).
- **Limits (the authors'):** studies without control groups and qualitative work are left out; each study got one code for how its scaffold changed, though many tutoring systems both fade by performance and let learners ask for hints; "none" often means "not described"; very different traditions are pooled. Two more from me: the fading comparisons are *between* studies, so whatever else differs between those studies is mixed in, and the control groups got no scaffolding at all, so the 0.46 is "scaffolding versus none", not "adaptive versus fixed scaffolding".

**Judgement.** Good evidence that support given *during* problem solving helps, across ages and kinds of scaffold. Weak and mixed evidence that fading it, or adapting it to performance, adds anything. Read with the 2025 replication ([§2.4](#24-contingent-tutoring-wood-wood--middleton-1978-and-its-replication-2025)): the support matters more than the rule for withdrawing it.

### 2.7 VanLehn (2011): what tutoring buys in practice

**Source.** VanLehn, "The relative effectiveness of human tutoring, intelligent tutoring systems, and other tutoring systems", *Educational Psychologist* 46(4), 197–221, [doi:10.1080/00461520.2011.611369](https://doi.org/10.1080/00461520.2011.611369). *Evidence type: narrative review of experiments, with mean effect sizes per comparison.* Read in full (downloaded by Macklin). VanLehn's [2012 talk slides](https://quality.mit.edu/files/2012/01/Quality-Symposium-Kurt-VanLehn.pdf), which I first relied on, reproduce the paper's Table 1 exactly.

- **What was included:** experiments with random assignment (of students, or of whole classes) comparing at least two kinds of tutoring with the same content; one-on-one only; human tutors had to be adult subject-matter experts; **STEM topics only**, with tasks that have clear right and wrong answers; published 1975–2010. Reading, second-language, music and sport were excluded, and studies of Carnegie Learning's Cognitive Tutors were excluded because their conditions used different content.
- **How:** the author alone applied the criteria; the formal database search was stopped early; when an experiment had several tests, **the largest effect size** was used; the means are plain averages of effect sizes. VanLehn says the review "does not meet current standards for meta-analyses". The answer-based row is taken from an older review (Kulik & Kulik 1991, 165 of its 248 studies), not from his own search.

| Compared with no tutoring | Effects | Mean effect size | Share reliable (*p* < .05) |
|---|---|---|---|
| Answer-based (feedback on final answers) | 165 | 0.31 | ~40% |
| Step-based (feedback and hints on each step) | 28 | 0.76 | 68% |
| Substep-based (dialogue about the reasoning behind each step) | 26 | 0.40 | 54% |
| Human tutors | 10 | 0.79 | 80% |

Direct comparisons: substep- versus step-based 0.16 (11 effects, none reliable), human versus step-based 0.21 (10 effects, 3 reliable), human versus substep-based −0.12 (5).

- **The belief it tested:** that effectiveness rises steadily as interaction gets finer, with human tutoring at *d* = 2.0. Not confirmed: effectiveness rises from answer-based to step-based, then **plateaus**.
- **Where "two sigma" came from:** the tutored groups in Bloom's 1984 studies were held to a **90%** mastery bar, the mastery-learning classes to 80%; mastery learning alone gave about 1.0 SD over ordinary classes. VanLehn reads Bloom's result as mostly a demonstration of mastery learning, not of tutoring. Only two studies in the review reached about 2.0; the next highest was 0.82.
- **Expert versus novice tutors:** expert tutors were more interactive, but the studies show little evidence that they were more effective.
- **His explanation of the plateau:** step-based systems, substep dialogue and human tutors all give enough feedback and prompting that students **finish problems doing most of the reasoning themselves**; with answer-only feedback students often guess or give up and miss the practice.
- **Limits (the author's):** content was controlled, unlike real tutoring; only learning gains were measured, not motivation or speed; few experiments in several comparisons; few human tutors overall; field studies replaced only one activity (usually homework), not whole courses.

**Judgement.** Still the best evidence on what interactive help is worth, with more caveats than the abstract suggests: a single-coder review, largest effects chosen, STEM tasks with right answers. Within those limits, most of the value is feedback and hints on each step of multi-step work, enough that the learner finishes the work themselves. Answer-only checking is the weakest form. This supports Learn's assignments with per-part checks and stuck-point logs more than it supports finer Socratic dialogue. The two-sigma correction also bears on Learn: a higher mastery bar was itself worth a large effect in Bloom's studies.

### 2.8 The region of proximal learning (Metcalfe & Kornell)

**Sources.** Metcalfe & Kornell, "A region of proximal learning model of study time allocation", *Journal of Memory and Language* 52 (2005), 463–477, [doi:10.1016/j.jml.2004.12.001](https://doi.org/10.1016/j.jml.2004.12.001); Kornell & Metcalfe, "Study efficacy and the region of proximal learning framework", *Journal of Experimental Psychology: Learning, Memory, and Cognition* 32(3) (2006), 609–622, [doi:10.1037/0278-7393.32.3.609](https://doi.org/10.1037/0278-7393.32.3.609). *Evidence type: laboratory experiments.* Both read in full.

- **The model (2005):** learners skip what they believe they know; among the rest they study the *almost*-known first, easiest to hardest; they stop studying an item when they sense learning has stalled. Eight experiments, each with about 24 Columbia students, on word pairs and vocabulary.
- **The test (2006):** honouring learners' own choices of what to study improved recall (.47 against .38 when choices were reversed). With limited study time and only unknown items available (Experiment 3a, 48 students, Spanish–English vocabulary), studying the easiest unknown items gave .28 correct, studying the hardest gave .12.

**Judgement.** Solid lab work, narrow material: college students, vocabulary, short time limits. It shows that **under limited time, effort on the almost-learned pays more than effort on the hardest**, and that learners' own sense of what is almost-learned is usable data. It says nothing about how hard a question should be during practice.

### 2.9 Wilson et al. (2019): the "Eighty Five Percent Rule"

**Source.** Wilson, Shenhav, Straccia & Cohen, "The Eighty Five Percent Rule for optimal learning", *Nature Communications* 10, 4646, [doi:10.1038/s41467-019-12552-4](https://doi.org/10.1038/s41467-019-12552-4). *Evidence type: proof and simulation.* Read in full.

- **What it shows:** for learners trained by stochastic gradient descent on binary classification with Gaussian noise, learning is fastest when training accuracy is about 85% (error 15.87%), and exponentially faster than at a fixed difficulty. Simulations: perceptrons, a two-layer network on MNIST, and a model of animal perceptual learning.
- **What it doesn't:** the optimum moves with the noise (82% for Laplacian noise, 75% for Cauchy); a Bayesian learner with perfect memory has no optimal difficulty at all; and the authors write that, to their knowledge, no work has addressed the effect of training accuracy on human learning, "an important direction for future work". A search on November 2, 2026 found no human experiment testing it.

**Judgement.** Not evidence for any target success rate in Learn. Quoted as "students learn best at 85%" it is folklore.

### 2.10 Desirable difficulties (Bjork) and what tested them

**Source of the idea.** Bjork (1994), "Memory and metamemory considerations in the training of human beings" (not reached), restated in Bjork & Bjork, "Making things hard on yourself, but in a good way", in Gernsbacher et al. (eds.), *Psychology and the Real World* (2011), pp. 56–64, [author's copy](https://bjorklab.psych.ucla.edu/wp-content/uploads/sites/13/2016/04/EBjork_RBjork_2011.pdf). *Evidence type: review chapter.*

- **Claim:** conditions that raise performance fastest during practice (massing, blocking, restudying) differ from those that build lasting learning (spacing, interleaving, testing, varied conditions). Current performance ("retrieval strength") is a poor guide to durable learning ("storage strength").
- **The bound:** difficulties are desirable only when they "trigger encoding and retrieval processes"; "if, however, the learner does not have the background knowledge or skills to respond to them successfully, they become undesirable difficulties."

**Later tests.**

- **Ruitenburg, Goos, Lambert, Kirschner, Jarodzka & Camp (2026)**, "A meta-analysis of the effectiveness and boundary conditions of retrieval practice, distributed practice, and interleaved practice in authentic school classrooms", *Educational Psychology Review* 38, 137, [doi:10.1007/s10648-026-10225-5](https://doi.org/10.1007/s10648-026-10225-5). *Meta-analysis*, read in full: 53 classroom studies (2006–2024), 7,303 pupils. Testing effect *g* = 0.37 (clear for factual knowledge, *g* = 0.53; not significant for conceptual or procedural knowledge, on few effect sizes); spacing *g* = 0.20; interleaving *g* = 0.40, moderated by feedback. Smaller than lab meta-analyses, as classroom effects usually are.
- **Brunmair & Richter (2019)**, "Similarity matters: A meta-analysis of interleaved learning and its moderators", *Psychological Bulletin* 145(11), 1029–1052, [doi:10.1037/bul0000209](https://doi.org/10.1037/bul0000209). *Meta-analysis* (multilevel random effects); read in full (downloaded by Macklin).
  - **Scope:** inductive learning only, that is, learning categories from examples (painters' styles, bird species, artificial objects, which kind of math problem calls for which formula, case descriptions, words), comparing interleaved with blocked study, nearly always followed by a classification test. Search to June 2018 in PsycINFO, Google Scholar and grey literature. **59 articles, 158 samples, 238 effect sizes, 8,466 participants**, mostly university students.
  - **Overall:** *g* = 0.42, 95% CI [0.34, 0.50], with high heterogeneity between samples (*I*² = 77%); 0.43 [0.35, 0.51] using only independent effects.
  - **By material:** paintings 0.67 [0.57, 0.77]; naturalistic photographs 0.35; artificial pictures 0.31; **math tasks 0.34 [0.11, 0.57]**; expository texts 0.21 [−0.06, 0.47], not significant; **words −0.39 [−0.64, −0.14], so blocking won** (13 effect sizes, few studies; the authors suspect the task types rather than words as such); tastes too few to judge. Heterogeneity was high within every kind of material except words.
  - **Similarity:** interleaving helped more when the categories were **similar to one another** and the examples within a category were **dissimilar**, and somewhat more for complex material. This is what the attentional-bias account predicts: interleaving draws attention to the differences between categories, blocking to what a category's members share.
  - **Timing:** interleaving worked when contrasting items came **in immediate succession** (*g* = 0.73 [0.51, 0.95]) and not when time separated them (0.22 [−0.13, 0.45], not significant); items separated by distractor items still showed an effect (0.51 [0.07, 0.96]). Only 17 effect sizes came from studies that compared these within one article, so the split is suggestive (corrected November 2, 2026, from the paper's text: an earlier version of this note put distractors with the non-significant time gaps). The **retention interval** (under 20 minutes or longer) did not moderate the effect, and retention and transfer tests did not differ.
  - **Who:** larger in student samples and in younger samples (mean ages 9.5–37, from the subset of studies reporting age).
  - **Publication bias:** trim-and-fill on independent effects suggests some (23 studies missing; adjusted *g* = 0.29 [0.20, 0.38]), concentrated in artificial-picture studies; a p-curve showed evidential value and no sign of p-hacking.
  - **The authors' conclusion:** clearly effective for complex visual categories that are hard to tell apart; they are "reluctant to recommend" it for math tasks, expository texts, grammar, foreign languages and words, where it could even hinder learning.
  - **Limits (the authors'):** few studies with educationally typical materials (math, texts) and few beyond university students; material type is confounded with method (non-visual studies used longer retention intervals and presentation times); similarity and complexity are ratings made by the authors' raters; age effects are between studies, not within learners.
- **Sinha & Kapur (2021)**, "When problem solving followed by instruction works: Evidence for productive failure", *Review of Educational Research* 91(5), 761–798, [doi:10.3102/00346543211019105](https://doi.org/10.3102/00346543211019105). *Meta-analysis* (three-level random effects); read in full (downloaded by Macklin). It compares problem solving *before* instruction with instruction first, with "productive failure" as the designed version of problem-first: rich problems that admit several approaches, then instruction that compares the learners' own attempts with the correct method.
  - **Corpus:** articles citing the founding productive-failure papers (Google Scholar, to June 2019); 45 articles, **53 studies, 166 comparisons**; 45% grades 6–10, 37% undergraduates, 15% grades 2–5; about three-quarters on math and physics.
  - **Results:** on conceptual knowledge and transfer, *g* = 0.36, 95% CI [0.20, 0.51], moderate heterogeneity (*I*² = 42%). On **procedural knowledge, *g* = −0.03 [−0.20, 0.15]** (51 comparisons): trying first neither helped nor hurt the learning of procedures. Conceptual (0.33) and transfer (0.40) outcomes did not differ significantly.
  - **Fidelity to the design mattered.** A study's fidelity score predicted its effect. Four features made a (marginally) significant difference: instruction that builds on the learners' own solutions (0.56 against 0.20), group work (0.49 against 0.19), evidence that learners generated several approaches (0.47 against 0.16), and dialogue rather than lecture in the instruction phase (0.55 against 0.24). But fidelity was confounded with design and length: quasi-experiments averaged 77% fidelity and randomised experiments 32%, and randomised comparisons gave *g* = 0.25 [0.04, 0.47].
  - **Age and kind of skill:** negative for grades 2–5 (−0.09) and for domain-general skills such as control of variables (−0.17); positive from grade 6 up. Prior knowledge was not measured as a moderator; whether a pretest was given made no significant difference.
  - **Publication bias:** none detected by funnel plot or Egger's test. The headline "true effect" of *g* = 0.87 is a p-curve estimate, which uses only the significant results; I would not lean on it.
  - **Limits (the authors'):** mostly math and physics; few studies report how often learners actually failed, so "failure" is inferred; no data on individual differences; criteria coded yes/no. Two more from me: the search was built on citations of the method's founding papers, one of whose authors is the second author here; and several subgroup intervals in the tables do not contain their own point estimates (for example −0.09 [−0.92, −0.16]), so the subgroup intervals should be read with care.

**Judgement.** Well supported, with a real bound: difficulty helps only when the learner can succeed at the retrieval or the attempt. That is the evidence-backed form of "keep the learner at the edge", and it puts the edge in terms of *whether the learner can respond*, not a fixed success rate. Productive failure adds a second bound: a failed first attempt pays off for **concepts and transfer**, not for procedures, and mainly when the instruction that follows works from the learner's own attempt.

### 2.11 The expertise reversal effect

**Sources.** Kalyuga, Ayres, Chandler & Sweller, "The expertise reversal effect", *Educational Psychologist* 38(1) (2003), 23–31, [doi:10.1207/S15326985EP3801_4](https://doi.org/10.1207/S15326985EP3801_4) (*narrative review of the authors' own experiments*; read in full from the University of Wollongong repository copy, which may be the authors' manuscript rather than the publisher's layout). Tetzlaff, Simonsmeier, Peters & Brod, "A cornerstone of adaptivity – A meta-analysis of the expertise reversal effect", *Learning and Instruction* 98 (2025), 102142, [doi:10.1016/j.learninstruc.2025.102142](https://doi.org/10.1016/j.learninstruc.2025.102142) (*meta-analysis*; read in full, downloaded by Macklin; open access under CC BY).

- **Claim (2003):** techniques that reduce working-memory load for novices (worked examples, explanations integrated into diagrams, added explanatory text, narration) lose their benefit or hurt as learners gain expertise, because redundant guidance still has to be processed. The paper is a narrative review, not a meta-analysis: it reports no effect sizes, no sample sizes and no search method, and it rests mainly on the authors' own UNSW laboratory's experiments:
  - electrical trainees reading circuit diagrams, with and without integrated text (1998), and industrial-machinery training, diagrams with and without narration, where the advantage reversed as the same learners were trained further (2000);
  - mechanical-trade apprentices on worked examples versus problems (2001), and database and spreadsheet learning (1999, 2001);
  - from other groups: high-school biology texts made more coherent, which helped low-knowledge readers only (McNamara et al. 1996), and Renkl and colleagues' finding that **gradually fading worked-out steps** beat an abrupt switch from examples to problems (2002; cited, not read here).
  - **How expertise was set:** trainees at different stages, the same learners after extra training sessions, prior familiarity, or measured knowledge; mental-effort ratings were used to argue for the working-memory explanation. One line of studies (isolated elements, Pollock et al. 2002) showed the benefit disappearing with expertise, not reversing.
  - **Limits:** a selection of mostly the authors' own studies, in technical and procedural training, with expertise often set by training stage; no quantitative synthesis. Its conclusion (tailor guidance to the learner's experience) is what the 2025 meta-analysis later tested.
- **Design (2025):** PRISMA-guided search of PsycINFO and ERIC (December 2022, updated November 2024); 1,589 unique records; included experiments that randomly assigned learners to instruction with more or less assistance and also had a measure of domain knowledge. "Assistance" is any change to the instruction meant to ease processing: worked examples, annotated or animated graphics, added explanations and the like. **60 studies, 176 effect sizes (88 for each knowledge level), 5,924 participants**, samples of 17 to 357 (median 73), published 1992–2024. Robust standard errors for effect sizes from the same study; two coders per study.
- **Results:**
  - low prior knowledge, more versus less assistance: *d* = 0.505, 95% CI [0.260, 0.750], with very high heterogeneity (*I*² = 90.9%);
  - high prior knowledge: *d* = −0.428, 95% CI [−0.647, −0.209], *I*² = 87.6%;
  - the difference between the two (the reversal itself): *d* = 0.971, 95% CI [0.631, 1.312], well below the 1.72 average in Kalyuga's 2007 narrative review;
  - no sign of publication bias (Egger's test *p* = .57 and .77).
- **Moderators.** The authors did **not** compare kinds of assistance, so the meta-analysis says nothing about which kinds of help reverse. They tested three moderators:
  - *How prior knowledge was established.* The harm to high-knowledge learners was largest when "experts" and "novices" were different grade levels (about *d* = −0.95) and weakest when prior knowledge was **measured** with a test (about −0.2 by my arithmetic from the dummy-coded table) or created by a short intervention. Learn's case is the measured one.
  - *Educational stage.* The benefit to novices was clear in secondary (0.70) and higher education (0.99) and unclear in primary school (2 studies).
  - *Subject.* The benefit to novices was weakest in humanities and language learning; 38 of the 60 studies were STEM.
- **The authors' reading:** the effect is not symmetric. Help gains novices more than it costs experts, so their practical advice is to give help rather than withhold it "when in doubt". Because learners gain knowledge at different rates, they recommend regular assessment and assistance removed gradually as knowledge grows, and name tutoring systems with a running model of the learner's knowledge as the natural place to do it.
- **Limits (the authors'):** knowledge and assistance were both split into two groups, so effects depend on how far apart the groups were; few studies in several moderator cells; the heterogeneity points to unmeasured study features; the analysis can't say why the effect occurs.

**Judgement.** Strong as evidence that **the right amount of help depends on measured prior knowledge**, with two qualifications that matter for Learn: the cost of over-helping a knowledgeable learner is small when knowledge is measured by a test, and the kinds of help weren't compared. Together with Belland et al. ([§2.6](#26-computer-based-scaffolding-and-fading-belland-et-al-2017)), it supports setting help from the skill's measured level, leaning towards giving it, more than it supports any particular fading schedule. The one fading practice with direct support is narrower: **worked examples whose steps are withdrawn one at a time as the learner gains skill** (Renkl et al., cited by Kalyuga et al.; not read here). Read with productive failure ([§2.10](#210-desirable-difficulties-bjork-and-what-tested-them)), the evidence splits by kind of knowledge: for **procedures**, novices learn more from worked examples (Kalyuga's experiments) and trying first gains nothing (Sinha & Kapur, *g* ≈ 0); for **concepts and transfer**, a first attempt followed by instruction built on it helps learners old enough to bring relevant prior knowledge.

### 2.12 Adaptive testing and item response theory

**Source.** Weiss, "Improving measurement quality and efficiency with adaptive testing", *Applied Psychological Measurement* 6(4) (1982), 473–492, [doi:10.1177/014662168200600408](https://doi.org/10.1177/014662168200600408) ([University of Minnesota copy](https://conservancy.umn.edu/bitstreams/f43fd89e-5c53-463d-936d-588e554640f5/download)). *Evidence type: review of the author's lab's simulations and live testing.* Read in full. Lord's *Applications of Item Response Theory* (1980) and Wainer et al.'s *Computerized Adaptive Testing: A Primer* are books I did not reach.

- **Item response theory** (IRT) models the chance of a right answer as a function of the learner's ability minus the item's difficulty, with an item's discrimination and (for multiple choice) a guessing floor.
- **Selection:** ask the item that gives the most information at the current estimate. Such items are ones the learner has about an even chance of getting right; an adaptive test leaves each examinee with about half right.
- **Efficiency:** in simulation and live testing, adaptive tests reached equal reliability with about **half** the items of conventional tests, and equal validity with about a third.
- **Stopping for a decision.** For mastery decisions (Kingsbury & Weiss), testing stops when the learner's Bayesian estimate and its confidence interval lie **wholly on one side of the cut score**. Learners far from the cut need few items, those near it more. Live testing with 463 college biology students supported the simulations.
- **Limits:** a single ability dimension; item parameters calibrated on large samples, which Learn's per-lesson pools will never have.

**Judgement.** Strong evidence that asking where the answer is uncertain beats a fixed list, and a ready-made stopping rule for "passed / not yet". Note the tension with section 2.9: the most *informative* item is a coin-flip for the learner, while the most *instructive* practice is one the learner can succeed at with effort.

### 2.13 Knowledge space theory and ALEKS

**Sources.** Falmagne, Koppen, Villano, Doignon & Johannesen, "Introduction to knowledge spaces: How to build, test, and search them", *Psychological Review* 97(2) (1990), 201–224, [doi:10.1037/0033-295X.97.2.201](https://doi.org/10.1037/0033-295X.97.2.201) (*theory, with one empirical application*; read in full). Doble, Matayoshi, Cosyn, Uzun & Karami, "A data-based simulation study of reliability for an adaptive assessment based on knowledge space theory", *International Journal of Artificial Intelligence in Education* 29 (2019), 258–282, [doi:10.1007/s40593-019-00176-0](https://doi.org/10.1007/s40593-019-00176-0) (*simulation from real data*; read in full). Doignon & Falmagne's *Knowledge Spaces* (1999) was not reached.

- **The model (1990).** A learner's **knowledge state** is the set of problems they can solve. Not every set is possible: prerequisites rule many out. Allowing unions of states means a skill can be reached by different routes, so the structure is a partial order, not a line. Answers are noisy: each item has a **careless-error** (slip) and a **lucky-guess** probability. In the paper's high-school test (24 problems, several hundred students), estimated careless-error rates "seem high", around .15 for some items.
- **Why not a decision tree.** With error-free answers, a binary decision tree can find any state. The authors say plainly that this procedure "cannot deal effectively" with careless errors, lucky guesses, or a state that changes during the test (early questions can revive what later ones ask). Their procedures keep a plausibility over all states, ask the problem that splits the plausible states most evenly, and update after each answer.
- **ALEKS in practice (2019).** Placement over 314 math items. It starts from a prior learned from earlier assessments, updates by Bayes' rule, offers **"I don't know"** instead of guessing (which cuts the number of questions), and stops at 29 questions or when no question would be informative. The final state may include an item the student got wrong, read as a slip. Across 742,851 real assessments, simulated and assessed scores correlated *r* = .958 (standard error about 5 percentage points).
- **The slip rate in practice.** A random unscored extra item measured how well the assessed state predicts answers. Students answered items **deep inside** their assessed state (three layers in) right only **79.8%** of the time (30–40% category, 8,411 cases).
- **Limits:** the 2019 authors work for ALEKS; the simulation draws its response probabilities from the same model; reliability is not validity.

**Judgement.** The closest existing answer to Macklin's "binary search along the graph". It keeps the idea (ask what splits the possibilities) and drops the procedure (one answer settles a branch). The 80% figure matters for Learn's mastery bar ([section 5](#53-measuring-a-skill-section-3)).

### 2.14 Searching with unreliable answers: probabilistic bisection

**Source.** Waeber, Frazier & Henderson, "Bisection search with noisy responses", *SIAM Journal on Control and Optimization* 51(3) (2013), 2261–2279, [doi:10.1137/120861898](https://doi.org/10.1137/120861898) ([author's copy](http://people.orie.cornell.edu/pfrazier/pub/2013_WaeberFrazierHenderson.pdf)). *Evidence type: proof.* Read the introduction and results. Horstein (1963) and Burnashev & Zigangirov (1974) are cited through it; Karp & Kleinberg (2007) was not reached.

- **The problem:** find a point on a line by asking "left or right of *x*?", when each answer is right only with probability *p* > ½.
- **Plain bisection fails** "almost surely": one wrong answer sends it down the wrong half for good.
- **Horstein's probabilistic bisection** keeps a probability density over where the point is, asks at its median, and updates by Bayes' rule. The paper proves its error shrinks geometrically, almost as fast as noise-free bisection.
- **Assumptions:** one point on one line, a known noise rate that is the same for every question, independent answers.

**Judgement.** This is the mathematically clean answer to "binary search with noisy answers", and it confirms the shape the other fields reached independently: a belief, a question at its middle, an update.

### 2.15 When "binary search" is the right picture, and when it breaks

| Binary search assumes | In Learn | So |
|---|---|---|
| One line of difficulty | Within one skill, questions roughly order by difficulty. Across skills, prerequisites branch (a partial order), and skills have several dimensions (explaining, implementing, debugging) | Search over states of the graph, not along a line (§2.13) |
| Every answer reliable | Multiple choice has a guess rate of 1/*k*. Written and code answers rarely guess but do slip; mastered items were answered right only about 80% of the time in ALEKS; the grader can be wrong | Keep a probability; never decide on one answer (§2.13, §2.14) |
| The learner fixed during the search | Testing is learning (§2.10); early questions revive knowledge for later ones (§2.13) | Expect drift; recheck surprises |
| Wrong conclusions cost the same either way | Wrongly crediting a prerequisite skips teaching the learner needs; wrongly doubting one costs a few minutes. Nothing in Learn is locked, and a later failure reopens the gap, which softens both | Ask more where a wrong credit would be expensive (many skills depend on it) |

**Verdict.** "Binary search" is the right *intuition* for which question to ask next: the one whose answer you're least sure of, near the middle of what is still possible. It is the wrong *procedure*: no single answer should discard half the possibilities.

## 3. What the three skills and tools do with these ideas

Read for their principles only, November 2, 2026: Matt Pocock's teach skill (`~/.agents/skills/teach/`), Macklin's adaptive-teacher skill (`~/.claude/skills/adaptive-teacher/`, SKILL.md and references), and learnharness's prober doctrine ([`10-probe-doctrine.md`](https://github.com/amosblomqvist/learnharness/blob/main/src/agent/prompts/prober/10-probe-doctrine.md); AGPL-3.0, a behaviour reference only, described here in my own words; the prober folder has no other files).

| | Leans on | Holds? |
|---|---|---|
| **teach** | The ZPD as "challenged just enough", worked out from records of what the learner has shown | The popular reading (§2.2); fine as a slogan, no mechanism |
| | Fluency versus storage strength; retrieval, spacing, interleaving as desirable difficulties | Yes (§2.10), with the "can respond successfully" bound left implicit |
| | Difficulty hurts while acquiring knowledge but helps while building skill | Its own heuristic; partly consistent with expertise reversal (§2.11) |
| | Tight, immediate feedback | Consistent with step-level feedback (§2.7) |
| | A record counts only demonstrated understanding, not coverage | Consistent with treating exposure as no evidence |
| **adaptive-teacher** | A frontier "just beyond unaided ability and within reach of hints" | The popular ZPD (§2.2) |
| | Every piece of evidence labelled unaided, hinted, post-explanation or corrected; assisted success never shows independence | Vygotsky's measurement idea, applied correctly (§2.1) |
| | A short hint ladder, escalating; a worked explanation when hints frustrate | Escalation is the 1978 rule that failed replication (§2.4), and adapting or fading scaffolds showed no added benefit across 144 studies (§2.6); switching to worked material for a struggling novice fits expertise reversal (§2.11) |
| | Separate purposes for a question: measurement, frontier teaching, fluency | Matches the measurement-versus-learning tension (§2.12 against §2.10) |
| | One discriminating check instead of walking back through basics; a failure opens only the gap it shows | Knowledge-space thinking (§2.13), done deterministically |
| **learnharness prober** | For each goal-relevant strand, bracket the edge between a floor (reliably right) and a ceiling (wrong), one question at a time | Binary search (§2.15) |
| | Start near the hardest thing the goal needs; jump up sharply after a confident right answer | A prior from the goal, which ALEKS also uses; one answer moving the bracket a long way is the fragile part |
| | A miss is ambiguous (slip, gap or misconception) and should be probed around | Correct (§2.13), though the bracket still moves on it |
| | Confidence and the learner's written thinking set the next question | Good: like ALEKS's "I don't know" (§2.13) |
| | Stop when every strand is bracketed | A stopping rule by decision, like adaptive mastery testing (§2.12) |

**Worth keeping:** adaptive-teacher's assistance labels and its split between measuring and teaching; the prober's use of confidence, its prior from the goal, and its suspicion of single misses. **Worth dropping:** the escalating ladder as a fixed rule, and any bracket that a single answer can move.

Learn's own tutor prompt (`native/crates/learn/prompts/src/tutor.md`) already asks the tutor to "find the exact edge of the confusion" one question at a time and to give "the smallest hint", telling outright after two honest tries. That is the conversational version of the same ideas, and the principles below apply to it too.

## 4. Notolibra's principles

Each principle is argued from the research above, with the strength of its evidence.

1. **Record unaided and assisted work separately; assisted success shows what is learnable next, not what is learned.** The ZPD's real content is that the two carry different information, and help only works within what the learner can follow. *Theory* ([Vygotsky](#21-vygotskys-zone-of-proximal-development); [Chaiklin](#22-chaiklin-2003-the-critique-of-the-popular-reading)), echoed by an *observational* study ([Wood et al. 1976](#23-scaffolding-wood-bruner--ross-1976)).
2. **Hold a belief, never a bracket.** Every placement, check and conversation updates a probability over what the learner knows. No single answer decides anything. *Proof and large-scale practice* ([Falmagne et al. 1990](#213-knowledge-space-theory-and-aleks); [Waeber et al. 2013](#214-searching-with-unreliable-answers-probabilistic-bisection); [Doble et al. 2019](#213-knowledge-space-theory-and-aleks)).
3. **Ask the question whose answer would change a decision, and stop when no answer would.** In placement and re-checks, ask where pass/not-pass is least certain, weighted by how many skills depend on it; stop when each decision near the edge is safe or the time is spent. *Simulation and live testing* ([Weiss 1982](#212-adaptive-testing-and-item-response-theory)).
4. **Measuring and teaching want different difficulty.** A measuring question is most informative when the learner is about as likely to miss as to get it right. A practice question should be one the learner can answer with effort, and with limited time, the almost-learned comes first. There is no fixed target such as 85%. *Lab experiments and theory* ([Weiss 1982](#212-adaptive-testing-and-item-response-theory); [Kornell & Metcalfe 2006](#28-the-region-of-proximal-learning-metcalfe--kornell); [Bjork & Bjork 2011](#210-desirable-difficulties-bjork-and-what-tested-them); [Wilson et al. 2019](#29-wilson-et-al-2019-the-eighty-five-percent-rule) for why not 85%).
5. **Make the learner produce, spaced over time, and mix what is easily confused.** Retrieval and spacing work in classrooms, most clearly for facts; skills need multi-step practice with feedback. Interleave where the learner must tell similar things apart (which rule, method or category applies), with the contrasting items next to each other; don't interleave for its own sake, and not for word lists. *Meta-analyses* ([Ruitenburg et al. 2026](#210-desirable-difficulties-bjork-and-what-tested-them); [Brunmair & Richter 2019](#210-desirable-difficulties-bjork-and-what-tested-them)).
6. **Feedback belongs at the step, so the learner finishes the work.** Most of tutoring's benefit comes from feedback and hints on each step of a multi-step task, enough that the learner completes it doing most of the reasoning; answer-only checking is the weakest form. Support during problem solving helps across ages and kinds of scaffold. *A narrative review of randomised experiments, STEM only* ([VanLehn 2011](#27-vanlehn-2011-what-tutoring-buys-in-practice)) and *a meta-analysis* ([Belland et al. 2017](#26-computer-based-scaffolding-and-fading-belland-et-al-2017)).
7. **Help is a hypothesis, not a ladder.** Give the help most likely to let the learner continue, record it, and check later without it. "More help after every failure" is not established; sometimes the right move is to wait, repeat, or switch to a worked example. *A preregistered null replication* ([Smit et al. 2025](#24-contingent-tutoring-wood-wood--middleton-1978-and-its-replication-2025)), *a meta-analysis* in which adapted and fading scaffolds did no better than fixed ones ([Belland et al. 2017](#26-computer-based-scaffolding-and-fading-belland-et-al-2017)), and *a review* ([van de Pol et al. 2010](#25-van-de-pol-volman--beishuizen-2010-what-scaffolding-research-has-found)).
8. **Set help by measured skill, not by the last answer, and when in doubt give it.** Strong guidance and worked examples for skills the learner is weak in; problems first for skills they are strong in. Help gains novices more than it costs experts, and the cost is small when knowledge is measured, so withhold help only where the goal is doing it alone. Fading on a schedule or by performance has no added evidence behind it, except withdrawing a worked example's steps one at a time. The kind of knowledge matters too: for a procedure the learner is new to, show a worked example first (trying first gains nothing for procedures); for a concept, a first attempt followed by an explanation built on that attempt helps conceptual understanding and transfer. *Meta-analyses* ([Tetzlaff et al. 2025](#211-the-expertise-reversal-effect); [Belland et al. 2017](#26-computer-based-scaffolding-and-fading-belland-et-al-2017); [Sinha & Kapur 2021](#210-desirable-difficulties-bjork-and-what-tested-them)) and *a narrative review of laboratory experiments* ([Kalyuga et al. 2003](#211-the-expertise-reversal-effect)).
9. **Mastered still makes mistakes.** A measurement that reads every wrong answer as missing knowledge will under-credit real mastery. Model slips, or set the bar from measured slip rates. *Large-scale data* ([Doble et al. 2019](#213-knowledge-space-theory-and-aleks); [Falmagne et al. 1990](#213-knowledge-space-theory-and-aleks)).
10. **The learner's own judgement is evidence, discounted.** "I already know this", "I don't know", confidence and "this blocks me" are cheap and informative: learners' choices of what is almost learned improved their learning, and "I don't know" shortens assessments. *Lab experiments and practice* ([Kornell & Metcalfe 2006](#28-the-region-of-proximal-learning-metcalfe--kornell); [Doble et al. 2019](#213-knowledge-space-theory-and-aleks)).
11. **Call things by what they are.** Say "the learner's edge", "unaided" and "assisted", "placement", not "ZPD", unless Vygotsky's sense is meant. *Theory* ([Chaiklin 2003](#22-chaiklin-2003-the-critique-of-the-popular-reading)); a matter of clarity.

## 5. What this means for learn-course-design.md

Proposals only; the design doc is unchanged. Numbers below come from `scripts/learn/mastery_model.py` (its `estimate`, run November 2, 2026, with NumPy under Python 3.13).

### 5.1 Placement's search (section 5, "Placement")

The design asks one or two written or code questions on the most advanced skills, lets success flow down, and on failure asks about the skills required, "like a binary search along the graph".

- **Confirm:** starting from what the learner reports and their record (a prior, as ALEKS and the prober both use); placements counting as evidence; a time budget; stopping "when every skill near the learner's edge is decided".
- **Change the search.** Replace "binary search along the graph" with: keep each skill's estimate; ask next the skill whose pass decision is most uncertain *and* on which most other skills depend; update after each answer, success flowing down and failure attributed by the answer's state. ALEKS's rule (ask what splits the plausible states) and the adaptive-mastery rule (stop when the interval is clear of the bar) are the two halves.
- **Don't descend on one wrong answer.** A written answer can be a slip. Before dropping a level, ask a second question on the same skill, or follow the `gap: [[…]]` the tutor diagnosed. Falmagne et al. note the tree procedure fails exactly here.
- **Start where the learner probably is, not always at the top.** Asking the hardest skill first is right when the learner reports advanced study ("I took calculus since"). Otherwise a failure at the top tells little, since most learners would fail it (Falmagne et al.'s worked example makes this point).
- **Give placement its own status.** Two right written answers on a top skill give each prerequisite (half weight) an estimate of 0.67 with a low end of **0.45**, and each grand-prerequisite (quarter weight) a low end of **0.34**: not passed, so they stay "needs more evidence". A prerequisite only passes after **six** right answers on the skill above it. The question a placement answers is "where should this learner start?", not "is this mastered?". Proposed: a `placed` mark for credited skills that takes them out of the queue's new and re-check suggestions without counting as passed or entering the grade; real evidence later replaces it.
- **Offer "I don't know"** on placement questions (and multiple choice generally), counted as wrong with no guessing. ALEKS does this to save questions; it also removes the guess rate's dilution.
- **Define "clearly not".** Use the same interval as "passed": decided when the low end is at or above the pass bar, or the high end below it.

### 5.2 The reassessment loop (section 4)

- **Confirm:** new questions every time; the repair before the re-check; "two failed re-checks change the approach" (it answers PATS's warning and fits principle 7). Mastery learning itself is well founded: in Bloom's studies, as VanLehn re-reads them, mastery-paced classes gained about 1 SD over ordinary ones, and tutored groups held to a 90% bar instead of 80% gained more again ([§2.7](#27-vanlehn-2011-what-tutoring-buys-in-practice)). The height of the bar mattered, which is one more reason to set Learn's bar from measured error rates (5.3).
- **Change the trigger.** As written, a "failed" re-check is one that leaves the skill not mastered. With the slip problem (5.3), a learner who truly answers 90% right will often not reach mastered, and could trip the change-of-approach rule while doing fine. Trigger on **no progress** instead: the estimate didn't rise, or the high end is under the pass bar.
- **Spacing.** "Soon, the same day or the next" is right for checking a repair landed (the adaptive-teacher skill calls this fill evidence). The `HELD_STABILITY` requirement of 7 days then supplies the delayed check that durable learning needs (§2.10). Confirm both.

### 5.3 Measuring a skill (section 3)

- **Confirm:** the probability per skill, guess rates, the cautious low end, "needs more evidence" (the adaptive-mastery stopping rule, §2.12), the discounts for hinted (0.5) and post-explanation (0) work (principle 1), and newest evidence first.
- **Account for slips.** Proficiency is defined as the chance of a right answer, so every slip counts against it, and the bar is high. Probability that a learner is judged mastered (low end ≥ 0.8) or passed (≥ 0.6) on a full measure of 10 written answers, by the share of fresh questions they truly get right:

  | True right rate | Judged mastered | Judged passed |
  |---|---|---|
  | 0.70 | 0.03 | 0.38 |
  | 0.80 | 0.11 | 0.68 |
  | 0.85 | 0.20 | 0.82 |
  | 0.90 | 0.35 | 0.93 |
  | 0.95 | 0.60 | 0.99 |

  ALEKS students got items well inside their mastered set right about 80% of the time. If Learn's learners are similar, most real mastery will read as "not yet". Two options:
  - **Model the slip:** a right answer's chance becomes *q* = *c* + (1 − *c* − *s*)·*p*, with *s* a slip rate per question type, and *p* now reads as "has the skill". Falmagne et al.'s model and knowledge tracing's guess-and-slip parameters do this.
  - **Calibrate the bar:** keep the model and choose the threshold and full measure from the table above, so a learner at the true rate we call mastery is judged mastered most of the time.

  Either way, add the table to `mastery_model.py`'s output, so the bar is chosen knowing the error rates.
- **Difficulty.** The *d*/3 and (6 − *d*)/3 weights are a rough stand-in for IRT's ability-minus-difficulty. Acceptable now; once pools have answer history, item difficulty could be estimated rather than set by the writer.

### 5.4 Help, hints and fading (sections 2 and 8, the tutor)

- **Confirm:** help recorded per part; worked solutions only when asked; `hints-only` for goals that require doing it alone; the redo days later, unaided.
- **Set help by the skill's estimate.** For a skill with a low estimate, offer a worked example or explanation early (novices gain *d* ≈ 0.5 from assistance). For one with a high estimate, start with the problem and offer help when asked; experts lose *d* ≈ 0.4 from unneeded help on average, but only about 0.2 when their knowledge was measured by a test, so the tutor should not hold help back to make a point. The tutor already sees each skill's estimate in `lesson_status`.
- **Keep help coming while the learner works, and don't build a fading schedule.** Support during problem solving is what the evidence backs (*g* = 0.46); scheduled or performance-based fading added nothing measurable. Fading in Learn then happens naturally: as a skill's estimate rises, the tutor offers less up front, and `hints-only` stays reserved for goals that require independence.
- **Match the first exposure to the kind of skill.** The design's study step already asks for a prediction before the source (`before:`), a light form of trying first. Two refinements follow from the research:
  - for a **conceptual** skill, let the prediction or a short problem come before the reading, and have the explainer or tutor start from the learner's own attempt ("instruction building on student solutions" was the strongest single feature of productive failure);
  - for a **procedural** skill the learner is new to, lead with a worked example. The course design's `explainer` purposes and `content:` order can say which, so the curriculum agent decides per skill.
- **Treat the hint ladder as a hypothesis.** Keep it as the default order of help, but let the tutor repeat a level, wait, or jump to a worked example, and log which help preceded each later unaided success. Learn then collects its own evidence on which help works for this learner, where the field has little.

### 5.5 How hard checks should be (sections 3 and 4, "Question types follow")

- **Placement questions:** pitched where the learner is about as likely to miss as to succeed, since that is where an answer is most informative (§2.12).
- **Re-checks and quizzes:** at the objective's Bloom level, at a difficulty the learner can answer with effort. Do not adopt a fixed success target such as 85% (§2.9).
- **Confirm** the production-first mix (two-thirds of a check's weight from written and code answers): recall beats recognition as practice, and the posttest format moderates the classroom testing effect (§2.10).
- **Mix confusable skills in re-checks and quizzes.** When a lesson has skills that are easily confused (the chain rule against the product rule, two distributions with similar shapes, two tensor operations with similar signatures), a re-check or FSRS-due quiz should mix them, with questions on the contrasting skills placed one after the other, so the learner must first decide which applies. The quiz writer can find such pairs from the graph (siblings under one prerequisite) and from `misconception` answers that confused them. Keep re-checks aimed at a single gap blocked, and don't interleave memory atoms that are word-like (names, vocabulary). Evidence: strongest for telling categories apart, positive but smaller for math tasks, negative for words (§2.10).

## 6. Open questions

- **What is Learn's slip rate?** Re-checks of mastered skills would measure it per question type. Until then, the choice in 5.3 rests on ALEKS's 80% figure, from math placement with a different population.
- **Is the tutor's grading error a kind of slip?** The dispute rate would estimate it.
- **Which help works for an LLM tutor?** No study tests contingency rules for LLM tutors at the level of the 2025 replication. Learn's own logs (help given, then unaided outcome) are a one-learner record, useful but not a trial.
- **Should placement credit count in the lesson's grade?** Proposed no (5.1), but it changes how fast a returning learner finishes.
- **Several dimensions per skill** (explaining, implementing, debugging): Learn measures one number per skill; the adaptive-teacher skill tracks capabilities separately. Whether to split is open.

## Sources

All read November 2, 2026. "Full text" means the paper itself was read; "abstract" means only the publisher's or indexer's abstract.

**Vygotsky and the ZPD**

- Vygotsky, L. S. (1934/1987). Thinking and speech, ch. 6, "The development of scientific concepts in childhood" (N. Minick, Trans.). In R. W. Rieber & A. S. Carton (Eds.), *The Collected Works of L. S. Vygotsky*, vol. 1. Plenum. Full text: [marxists.org](https://www.marxists.org/archive/vygotsky/works/words/ch06.htm).
- Vygotsky, L. S. (1978). Interaction between learning and development. In M. Cole et al. (Eds.), *Mind in Society*, pp. 79–91. Harvard University Press. **Not reached**; the p. 86 definition is quoted through Chaiklin (2003) and van de Pol et al. (2010).
- Chaiklin, S. (2003). The zone of proximal development in Vygotsky's analysis of learning and instruction. In A. Kozulin et al. (Eds.), *Vygotsky's Educational Theory in Cultural Context*, pp. 39–64. Cambridge University Press. [doi:10.1017/CBO9780511840975.004](https://doi.org/10.1017/CBO9780511840975.004). Full text, from an unofficial repost.

**Scaffolding and contingent tutoring**

- Wood, D., Bruner, J. S., & Ross, G. (1976). The role of tutoring in problem solving. *Journal of Child Psychology and Psychiatry*, 17(2), 89–100. [doi:10.1111/j.1469-7610.1976.tb00381.x](https://doi.org/10.1111/j.1469-7610.1976.tb00381.x). Full text.
- Wood, D., Wood, H., & Middleton, D. (1978). An experimental evaluation of four face-to-face teaching strategies. *International Journal of Behavioral Development*, 1(2), 131–147. [doi:10.1177/016502547800100203](https://doi.org/10.1177/016502547800100203). **Not reached**; described through Smit et al. (2025).
- Wood, D., & Middleton, D. (1975), and Wood, D. (2002): **not reached**; cited through Smit et al. (2025).
- Smit, N., de Kleijn, R. A. M., Wicherts, J. M., & van de Pol, J. (2025). What it takes to tutor: A preregistered direct replication of the scaffolding experimental study by D. Wood et al. (1978). *Journal of Educational Psychology*, 117, 1313–1329. [doi:10.1037/edu0000965](https://doi.org/10.1037/edu0000965); [Tilburg repository](https://research.tilburguniversity.edu/en/publications/7e25ec6d-a252-49b0-8059-7003e4f2ddcc). Full text (downloaded by Macklin; private study only, not copied into the repo).
- van de Pol, J., Volman, M., & Beishuizen, J. (2010). Scaffolding in teacher–student interaction: A decade of research. *Educational Psychology Review*, 22, 271–296. [doi:10.1007/s10648-010-9127-6](https://doi.org/10.1007/s10648-010-9127-6). Full text.
- Belland, B. R., Walker, A. E., Kim, N. J., & Lefler, M. (2017). Synthesizing results from empirical research on computer-based scaffolding in STEM education: A meta-analysis. *Review of Educational Research*, 87(2), 309–344. [doi:10.3102/0034654316670999](https://doi.org/10.3102/0034654316670999). Full text, including the subgroup figures (downloaded by Macklin; not copied into the repo).
- VanLehn, K. (2011). The relative effectiveness of human tutoring, intelligent tutoring systems, and other tutoring systems. *Educational Psychologist*, 46(4), 197–221. [doi:10.1080/00461520.2011.611369](https://doi.org/10.1080/00461520.2011.611369). Full text (downloaded by Macklin; private study only, not copied into the repo). VanLehn's [2012 slides](https://quality.mit.edu/files/2012/01/Quality-Symposium-Kurt-VanLehn.pdf) reproduce its Table 1 exactly.

**Difficulty, choice of what to study, and fading**

- Metcalfe, J., & Kornell, N. (2005). A region of proximal learning model of study time allocation. *Journal of Memory and Language*, 52, 463–477. [doi:10.1016/j.jml.2004.12.001](https://doi.org/10.1016/j.jml.2004.12.001). Full text.
- Kornell, N., & Metcalfe, J. (2006). Study efficacy and the region of proximal learning framework. *Journal of Experimental Psychology: Learning, Memory, and Cognition*, 32(3), 609–622. [doi:10.1037/0278-7393.32.3.609](https://doi.org/10.1037/0278-7393.32.3.609). Full text.
- Wilson, R. C., Shenhav, A., Straccia, M., & Cohen, J. D. (2019). The Eighty Five Percent Rule for optimal learning. *Nature Communications*, 10, 4646. [doi:10.1038/s41467-019-12552-4](https://doi.org/10.1038/s41467-019-12552-4). Full text.
- Bjork, R. A. (1994). Memory and metamemory considerations in the training of human beings. In J. Metcalfe & A. Shimamura (Eds.), *Metacognition*, pp. 185–205. MIT Press. **Not reached.**
- Bjork, E. L., & Bjork, R. A. (2011). Making things hard on yourself, but in a good way: Creating desirable difficulties to enhance learning. In M. A. Gernsbacher et al. (Eds.), *Psychology and the Real World*, pp. 56–64. Worth. Full text: [author's copy](https://bjorklab.psych.ucla.edu/wp-content/uploads/sites/13/2016/04/EBjork_RBjork_2011.pdf).
- Ruitenburg, S. K., Goos, M., Lambert, G., Kirschner, P. A., Jarodzka, H., & Camp, G. (2026). A meta-analysis of the effectiveness and boundary conditions of retrieval practice, distributed practice, and interleaved practice in authentic school classrooms. *Educational Psychology Review*, 38, 137. [doi:10.1007/s10648-026-10225-5](https://doi.org/10.1007/s10648-026-10225-5). Full text.
- Brunmair, M., & Richter, T. (2019). Similarity matters: A meta-analysis of interleaved learning and its moderators. *Psychological Bulletin*, 145(11), 1029–1052. [doi:10.1037/bul0000209](https://doi.org/10.1037/bul0000209). Full text (downloaded by Macklin; licensed for personal use, not copied into the repo). Its supplementary materials were not read.
- Sinha, T., & Kapur, M. (2021). When problem solving followed by instruction works: Evidence for productive failure. *Review of Educational Research*, 91(5), 761–798. [doi:10.3102/00346543211019105](https://doi.org/10.3102/00346543211019105). Full text (downloaded by Macklin; not copied into the repo). Its supplementary forest plots were not read.
- Kalyuga, S., Ayres, P., Chandler, P., & Sweller, J. (2003). The expertise reversal effect. *Educational Psychologist*, 38(1), 23–31. [doi:10.1207/S15326985EP3801_4](https://doi.org/10.1207/S15326985EP3801_4). Full text, read from the [University of Wollongong Research Online](https://ro.uow.edu.au/edupapers/136) copy (possibly the authors' manuscript; cite the published version). The studies it reviews, including Renkl et al. (2002) on fading worked examples, were not read.
- Tetzlaff, L., Simonsmeier, B. A., Peters, T., & Brod, G. (2025). A cornerstone of adaptivity – A meta-analysis of the expertise reversal effect. *Learning and Instruction*, 98, 102142. [doi:10.1016/j.learninstruc.2025.102142](https://doi.org/10.1016/j.learninstruc.2025.102142). Full text (open access, CC BY; Macklin's download of the [peDOCS copy](https://doi.org/10.25656/01:34113)). Its supplementary forest plots were not read.

**Probing: adaptive testing, knowledge spaces, noisy search**

- Weiss, D. J. (1982). Improving measurement quality and efficiency with adaptive testing. *Applied Psychological Measurement*, 6(4), 473–492. [doi:10.1177/014662168200600408](https://doi.org/10.1177/014662168200600408). Full text: [University of Minnesota](https://conservancy.umn.edu/bitstreams/f43fd89e-5c53-463d-936d-588e554640f5/download).
- Lord, F. M. (1980). *Applications of Item Response Theory to Practical Testing Problems*. Erlbaum; Wainer, H., et al. (2000). *Computerized Adaptive Testing: A Primer* (2nd ed.). Erlbaum. **Books not reached.**
- Falmagne, J.-C., Koppen, M., Villano, M., Doignon, J.-P., & Johannesen, L. (1990). Introduction to knowledge spaces: How to build, test, and search them. *Psychological Review*, 97(2), 201–224. [doi:10.1037/0033-295X.97.2.201](https://doi.org/10.1037/0033-295X.97.2.201). Full text.
- Doble, C., Matayoshi, J., Cosyn, E., Uzun, H., & Karami, A. (2019). A data-based simulation study of reliability for an adaptive assessment based on knowledge space theory. *International Journal of Artificial Intelligence in Education*, 29, 258–282. [doi:10.1007/s40593-019-00176-0](https://doi.org/10.1007/s40593-019-00176-0). Full text.
- Doignon, J.-P., & Falmagne, J.-C. (1999). *Knowledge Spaces*. Springer. **Not reached.**
- Waeber, R., Frazier, P. I., & Henderson, S. G. (2013). Bisection search with noisy responses. *SIAM Journal on Control and Optimization*, 51(3), 2261–2279. [doi:10.1137/120861898](https://doi.org/10.1137/120861898). Full text: [author's copy](http://people.orie.cornell.edu/pfrazier/pub/2013_WaeberFrazierHenderson.pdf).
- Horstein, M. (1963), and Burnashev, M. V., & Zigangirov, K. S. (1974): cited through Waeber et al. (2013). Karp, R. M., & Kleinberg, R. (2007), Noisy binary search and its applications, *SODA 2007*: **not reached.**

**Read later the same day.** VanLehn (2011), Tetzlaff et al. (2025) and Belland et al. (2017) first stopped at bot checks; Macklin downloaded them, and sections 1, 2.6, 2.7, 2.11, 4 and 5.4 were revised from the full texts. He then downloaded Kalyuga et al. (2003) and Sinha & Kapur (2021), and sections 1, 2.10, 2.11, 4 and 5.4 were revised again. Last, he downloaded Brunmair & Richter (2019), and sections 1, 2.10, 4 and 5.5 were revised. Every study whose effect sizes this doc relies on has now been read in full; a few figures still come second-hand and are marked where they appear (Bloom's studies through VanLehn, Kalyuga's 2007 review through Tetzlaff et al., Wood et al. 1978 through Smit et al.).

**Skills and tools** (read for their principles; no text copied): the teach skill (`~/.agents/skills/teach/`, all files); the adaptive-teacher skill (`~/.claude/skills/adaptive-teacher/SKILL.md`, `references/learner-model.md`, `teaching-contract.md`, `question-contract.md`, `assessment-contract.md`); learnharness's [prober doctrine](https://github.com/amosblomqvist/learnharness/blob/main/src/agent/prompts/prober/10-probe-doctrine.md) (main branch, AGPL-3.0).
