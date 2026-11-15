//! The course page's Settings tab (docs/learn-language-courses.md, "Limits
//! are settings, the defaults a guide"): the lesson's limits, each review's
//! own caps and its stages, then Learn's limits across every lesson
//! (`Learning/Settings.md`) and whether card audio plays by itself
//! (`autoplay_audio`, a switch). Each value shows where it came from
//! (default, set by you, set by the tutor); a change is written with
//! `settings::apply(.., SetBy::You, ..)`, and Reset puts it back to its
//! default. Macklin: limits "should be able to be manually set by the user
//! or set for them by the tutor on request; the defaults are just a guide".

use super::cards_view::probe;
use super::pane::LearnPane;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use learn::settings::{self, After, Change, SetBy};
use ui::StyledExt as _;

/// What a review's own caps start at, once added.
const FIRST_NEW_CAP: u32 = 5;
const FIRST_REVIEW_CAP: u32 = 50;

/// Where a setting is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// The lesson's note.
    Lesson(usize),
    /// `Learning/Settings.md`.
    Learn,
}

fn set_by_badge(by: SetBy) -> ui::Badge {
    match by {
        SetBy::Default => ui::Badge::new(by.label()),
        SetBy::You => ui::Badge::new(by.label()).tone(ui::Tone::Accent),
        SetBy::Tutor => ui::Badge::new(by.label()).tone(ui::Tone::Accent).outline(),
    }
}

impl LearnPane {
    /// Writes `changes` as the learner's, to the lesson's note or Learn's settings.
    pub fn apply_settings(&mut self, scope: Scope, changes: Vec<Change>, cx: &mut Context<Self>) {
        let result = match scope {
            Scope::Lesson(li) => {
                let Some(data) = self.library.lessons.get(li) else { return };
                let path = data.lesson.path.clone();
                let defaults = data.lesson.default_limits();
                self.read_note(&path).and_then(|text| settings::apply(&text, &changes, SetBy::You, defaults)).map(|text| {
                    if let Some(lesson) = learn::lesson::Lesson::parse(&path, &text) {
                        self.library.lessons[li].lesson = lesson;
                    }
                    (path, text)
                })
            }
            Scope::Learn => {
                let path = settings::path();
                let current = self.read_note(&path).unwrap_or_else(|_| settings::new_note());
                settings::apply(&current, &changes, SetBy::You, (settings::DEFAULT_NEW, settings::DEFAULT_REVIEWS)).map(|text| {
                    let parsed = settings::Settings::parse(&text);
                    self.library.settings = parsed;
                    for data in &mut self.library.lessons {
                        data.across =
                            learn::library::Across { new_per_day: parsed.new_per_day.value, reviews_per_day: parsed.reviews_per_day.value };
                    }
                    (path, text)
                })
            }
        };
        match result {
            Ok((path, text)) => {
                let said: Vec<String> = changes.iter().map(Change::describe).collect();
                log::info!("learn: settings: {} in {path}, set by you", said.join("; "));
                self.cards.generation += 1;
                self.save(vec![(path, text)], cx);
            }
            Err(error) => self.notice = Some((error, true)),
        }
        cx.notify();
    }

    /// One limit: its name and what it's for, a stepper, who set it, and Reset.
    #[allow(clippy::too_many_arguments)]
    fn limit_row(
        &self,
        id: &'static str,
        label: &str,
        detail: String,
        value: u32,
        by: SetBy,
        step: u32,
        scope: Scope,
        make: fn(Option<u32>) -> Change,
        c: ui::Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let targets = self.cards.targets.clone();
        let stepper = ui::Stepper::new(id, div().w(px(44.)).flex().justify_center().tabular_nums().child(value.to_string()))
            .when(value > 0, |s| {
                s.on_decrement(
                    cx.listener(move |this, _, _, cx| this.apply_settings(scope, vec![make(Some(value.saturating_sub(step)))], cx)),
                )
            })
            .on_increment(cx.listener(move |this, _, _, cx| this.apply_settings(scope, vec![make(Some(value + step))], cx)));
        let reset = (by != SetBy::Default).then(|| {
            div()
                .relative()
                .child(
                    ui::Button::new((id, 1usize))
                        .label("Reset to default")
                        .ghost()
                        .small()
                        .on_click(cx.listener(move |this, _, _, cx| this.apply_settings(scope, vec![make(None)], cx))),
                )
                .child(probe(&targets, format!("{id}:reset")))
        });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .py_3()
            .border_b_1()
            .border_color(c.border)
            .child(
                div()
                    .flex_1()
                    .min_w(px(220.))
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(div().text_style(ui::Type::Body).child(label.to_owned()))
                    .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(detail)),
            )
            .child(div().relative().child(stepper).child(probe(&targets, id.to_owned())))
            .child(div().w(px(110.)).flex().child(set_by_badge(by)))
            .child(div().w(px(130.)).flex().justify_end().children(reset))
            .into_any_element()
    }

    /// The Settings tab: the lesson's settings, then Learn's.
    pub(super) fn render_settings_tab(&self, li: usize, c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let data = &self.library.lessons[li];
        let lesson = &data.lesson;
        let (new_default, reviews_default) = lesson.default_limits();
        let minutes = lesson.minutes_per_day.map_or("no time a day set".to_owned(), |m| format!("{m} min a day"));
        let scope = Scope::Lesson(li);
        let heading = |title: &str, line: String| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .pb_1()
                .child(div().text_style(ui::Type::Heading).child(title.to_owned()))
                .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(line))
        };
        let sub = |title: &str, by: Option<SetBy>| {
            div()
                .pt_6()
                .pb_1()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_style(ui::Type::Caption)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c.muted_foreground)
                        .child(title.to_uppercase()),
                )
                .children(by.map(set_by_badge))
        };
        let mut page = div().max_w(px(860.)).flex().flex_col();
        page = page
            .child(heading("This lesson", format!("Its limits a day, each review's own caps and when each review starts. The defaults follow its time a day ({minutes}) until you or the tutor set them.")))
            .child(self.limit_row("learn-settings-new", "New cards a day", format!("Default {new_default}, from its time a day"), lesson.new_per_day, lesson.set_by("new_per_day"), 1, scope, Change::NewPerDay, c, cx))
            .child(self.limit_row("learn-settings-reviews", "Reviews a day", format!("Default {reviews_default}, ten for each new card"), lesson.reviews_per_day, lesson.set_by("reviews_per_day"), 10, scope, Change::ReviewsPerDay, c, cx));
        // Each review of the lesson's decks, by name, as the first deck with it orders them.
        let mut reviews: Vec<(String, usize, usize)> = Vec::new();
        for (d, deck) in data.decks.iter().enumerate() {
            for (k, r) in deck.reviews.iter().enumerate() {
                if !reviews.iter().any(|(n, _, _)| n.eq_ignore_ascii_case(&r.name)) {
                    reviews.push((r.name.clone(), d, k));
                }
            }
        }
        if !reviews.is_empty() {
            page = page.child(sub("Each review's own caps", Some(lesson.set_by("review_limits"))));
            for (i, (name, _, _)) in reviews.iter().enumerate() {
                let limit = lesson.review_limits.iter().find(|l| l.review.eq_ignore_ascii_case(name)).cloned();
                let (new, all) = (limit.as_ref().and_then(|l| l.new_per_day), limit.as_ref().and_then(|l| l.reviews_per_day));
                let cap = |which: usize, value: Option<u32>, step: u32, first: u32, cx: &mut Context<Self>| {
                    let review = name.clone();
                    let change = move |v: Option<u32>| {
                        let (n, r) = if which == 0 { (v, all) } else { (new, v) };
                        Change::ReviewLimit { review: review.clone(), new_per_day: n, reviews_per_day: r }
                    };
                    let less = change.clone();
                    let text = value.map_or("none".to_owned(), |v| v.to_string());
                    ui::Stepper::new(
                        ("learn-settings-cap", i * 2 + which),
                        div().w(px(44.)).flex().justify_center().tabular_nums().child(text),
                    )
                    .when(value.is_some(), |s| {
                        s.on_decrement(cx.listener(move |this, _, _, cx| {
                            let v = value.unwrap_or(0);
                            this.apply_settings(scope, vec![less(if v <= step { None } else { Some(v - step) })], cx)
                        }))
                    })
                    .on_increment(cx.listener(move |this, _, _, cx| {
                        this.apply_settings(scope, vec![change(Some(value.map_or(first, |v| v + step)))], cx)
                    }))
                };
                let review = name.clone();
                let reset = limit.is_some().then(|| {
                    ui::Button::new(("learn-settings-cap-reset", i)).label("No caps of its own").ghost().small().on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.apply_settings(
                                scope,
                                vec![Change::ReviewLimit { review: review.clone(), new_per_day: None, reviews_per_day: None }],
                                cx,
                            )
                        },
                    ))
                });
                page = page.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_3()
                        .py_2p5()
                        .border_b_1()
                        .border_color(c.border)
                        .child(div().flex_1().min_w(px(160.)).text_style(ui::Type::Body).child(name.clone()))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child("new"))
                                .child(cap(0, new, 1, FIRST_NEW_CAP, cx)),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child("reviews"))
                                .child(cap(1, all, 10, FIRST_REVIEW_CAP, cx)),
                        )
                        .child(div().w(px(150.)).flex().justify_end().children(reset)),
                );
            }
            // The stages: when each review after the first starts.
            page = page.child(sub("When each review starts", Some(lesson.set_by("stages"))));
            for (i, (name, d, k)) in reviews.iter().enumerate() {
                let deck = &data.decks[*d];
                let rule = lesson.stages.iter().find(|r| r.review.eq_ignore_ascii_case(name));
                let (after, stability) = match rule {
                    Some(r) => (r.after.clone(), r.stability),
                    None => deck.stage(*k, &[]),
                };
                let others: Vec<String> = reviews.iter().map(|(n, _, _)| n.clone()).filter(|n| n != name).collect();
                let mut options = vec!["With the card".to_owned()];
                options.extend(others.iter().map(|n| format!("After {n}")));
                if let After::Place(p) = &after {
                    options.push(format!("After {}", p.trim_start_matches("[[").trim_end_matches("]]")));
                }
                let at = match &after {
                    After::Start => 0,
                    After::Review(r) => others.iter().position(|n| n.eq_ignore_ascii_case(r)).map_or(0, |p| p + 1),
                    After::Place(_) => options.len() - 1,
                };
                let review = name.clone();
                let choices = others.clone();
                let kept = after.clone();
                let select = ui::Select::new(("learn-settings-stage", i)).options(options).selected(Some(at)).on_change(cx.listener(
                    move |this, index: &usize, _, cx| {
                        let after = match index.checked_sub(1) {
                            None => After::Start,
                            Some(j) => choices.get(j).map_or_else(|| kept.clone(), |n| After::Review(n.clone())),
                        };
                        this.apply_settings(scope, vec![Change::Stage { review: review.clone(), rule: Some((after, stability)) }], cx);
                    },
                ));
                let days = matches!(after, After::Review(_)).then(|| {
                    let (more, less) = ((name.clone(), after.clone()), (name.clone(), after.clone()));
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child("at"))
                        .child(
                            ui::Stepper::new(
                                ("learn-settings-stability", i),
                                div().w(px(52.)).flex().justify_center().tabular_nums().child(format!("{stability} d")),
                            )
                            .when(stability >= 1., |s| {
                                s.on_decrement(cx.listener(move |this, _, _, cx| {
                                    this.apply_settings(
                                        scope,
                                        vec![Change::Stage {
                                            review: less.0.clone(),
                                            rule: Some((less.1.clone(), (stability - 1.).max(0.))),
                                        }],
                                        cx,
                                    )
                                }))
                            })
                            .on_increment(cx.listener(move |this, _, _, cx| {
                                this.apply_settings(
                                    scope,
                                    vec![Change::Stage { review: more.0.clone(), rule: Some((more.1.clone(), stability + 1.)) }],
                                    cx,
                                )
                            })),
                        )
                        .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child("stability"))
                });
                let review = name.clone();
                let reset = rule.is_some().then(|| {
                    ui::Button::new(("learn-settings-stage-reset", i)).label("Reset to default").ghost().small().on_click(cx.listener(
                        move |this, _, _, cx| this.apply_settings(scope, vec![Change::Stage { review: review.clone(), rule: None }], cx),
                    ))
                });
                page = page.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_3()
                        .py_2p5()
                        .border_b_1()
                        .border_color(c.border)
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(160.))
                                .flex()
                                .flex_col()
                                .child(div().text_style(ui::Type::Body).child(name.clone()))
                                .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(if rule.is_some() {
                                    "the lesson's own stage"
                                } else {
                                    "the default stage"
                                })),
                        )
                        .child(div().w(px(200.)).child(select))
                        .children(days)
                        .child(div().w(px(130.)).flex().justify_end().children(reset)),
                );
            }
            // A deck's own stages and caps win over the lesson's: said, not edited here.
            let overrides: Vec<String> = data
                .decks
                .iter()
                .filter(|d| !d.stages.is_empty() || !d.review_limits.is_empty())
                .map(|d| {
                    let mut parts: Vec<String> = d.stages.iter().map(|s| format!("{} after {}", s.review, s.after.text())).collect();
                    parts.extend(d.review_limits.iter().map(|l| format!("{} capped", l.review)));
                    format!("{}: {}", d.title, parts.join(", "))
                })
                .collect();
            if !overrides.is_empty() {
                page =
                    page.child(div().pt_2().text_style(ui::Type::Small).text_color(c.muted_foreground).child(format!(
                        "Decks with their own (they win over the lesson's; edit the deck's note): {}",
                        overrides.join("; ")
                    )));
            }
        }
        // Learn's limits across every lesson.
        let across = self.library.settings;
        let all = Scope::Learn;
        page = page
            .child(div().pt_10().child(heading(
                "All lessons",
                format!("Learn's limits across every lesson and its audio, kept in {} so they move with the vault.", settings::path()),
            )))
            .child(self.limit_row(
                "learn-settings-all-new",
                "New cards a day",
                format!("Default {}", settings::DEFAULT_NEW),
                across.new_per_day.value,
                across.new_per_day.set_by,
                5,
                all,
                Change::NewPerDay,
                c,
                cx,
            ))
            .child(self.limit_row(
                "learn-settings-all-reviews",
                "Reviews a day",
                format!("Default {}", settings::DEFAULT_REVIEWS),
                across.reviews_per_day.value,
                across.reviews_per_day.set_by,
                10,
                all,
                Change::ReviewsPerDay,
                c,
                cx,
            ))
            .child(self.autoplay_row(c, cx));
        page.children(self.render_notice(c)).into_any_element()
    }

    /// Whether card audio plays by itself (`autoplay_audio`, Learn's): a
    /// switch, who set it, and Reset.
    fn autoplay_row(&self, c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let setting = self.library.settings.autoplay_audio;
        let targets = self.cards.targets.clone();
        let pane = cx.entity().downgrade();
        let switch = ui::Switch::new("learn-settings-autoplay")
            .checked(setting.value)
            .accessibility_label("Play card audio by itself")
            .on_change(move |on: &bool, _, cx| {
                let on = *on;
                let _ = pane.update(cx, |this, cx| this.apply_settings(Scope::Learn, vec![Change::AutoplayAudio(Some(on))], cx));
            });
        let reset =
            (setting.set_by != SetBy::Default).then(|| {
                div()
                    .relative()
                    .child(
                        ui::Button::new(("learn-settings-autoplay", 1usize)).label("Reset to default").ghost().small().on_click(
                            cx.listener(|this, _, _, cx| this.apply_settings(Scope::Learn, vec![Change::AutoplayAudio(None)], cx)),
                        ),
                    )
                    .child(probe(&targets, "learn-settings-autoplay:reset".into()))
            });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .py_3()
            .border_b_1()
            .border_color(c.border)
            .child(div().flex_1().min_w(px(220.)).flex().flex_col().gap_0p5().child(div().text_style(ui::Type::Body).child("Play card audio by itself")).child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child("A card's clip plays on its first look, with the answer, and on a front that has one. R plays it again. Default on.")))
            .child(div().relative().w(px(44.)).flex().justify_center().child(switch).child(probe(&targets, "learn-settings-autoplay".into())))
            .child(div().w(px(110.)).flex().child(set_by_badge(setting.set_by)))
            .child(div().w(px(130.)).flex().justify_end().children(reset))
            .into_any_element()
    }

    /// Verification runs: the lesson's new cards a day and who set it, and Learn's.
    pub fn settings_for_test(&self) -> Option<((u32, SetBy), (u32, SetBy))> {
        let li = self.lesson_index()?;
        let lesson = &self.library.lessons[li].lesson;
        Some((
            (lesson.new_per_day, lesson.set_by("new_per_day")),
            (self.library.settings.new_per_day.value, self.library.settings.new_per_day.set_by),
        ))
    }
}
