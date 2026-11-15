//! Proposed task changes in a reply (docs/tasks.md → Redesign, November 5,
//! 2026; `chat_model::proposals`): the chat's schedule changes wait in the
//! vault's proposal (`crate::organize::proposals`), and the turn that made
//! them shows a card of its numbered rows. Each row's check leaves it out;
//! Apply applies the checked rows as one undo step, Discard drops them,
//! Show in Today opens the Tasks applet on Today, where the same rows are
//! drawn on the timeline. The card and Today's banner read the same
//! proposal, so they stay in step; a settled proposal's card says what
//! became of it.

use super::*;
use crate::organize::service::{Organize, OrganizeEvent};
use ::organize::proposal::{Change, Outcome, Proposal};

/// The Organize entity the open chat watches for its proposals' changes.
#[derive(Default)]
pub(super) struct ProposalWatch(Option<(EntityId, u64, Subscription)>);

impl ChatPane {
    /// Redraws the proposal cards when the vault's proposals change.
    fn watch_proposals(&mut self, organize: &Entity<Organize>, cx: &mut Context<Self>) {
        if self.proposal_watch.0.as_ref().is_some_and(|(id, ..)| *id == organize.entity_id()) {
            return;
        }
        let revision = organize.read(cx).revisions.proposal;
        let subscription = cx.observe(organize, |this, organize, cx| {
            let revision = organize.read(cx).revisions.proposal;
            let Some((_, seen, _)) = this.proposal_watch.0.as_mut() else { return };
            if *seen == revision {
                return;
            }
            *seen = revision;
            let rows: Vec<usize> =
                this.rows.iter().enumerate().filter(|(_, r)| matches!(r, Row::Proposal { .. })).map(|(i, _)| i).collect();
            for ix in rows {
                this.list.remeasure_items(ix..ix + 1);
            }
            cx.notify();
        });
        self.proposal_watch.0 = Some((organize.entity_id(), revision, subscription));
    }

    pub(super) fn render_proposal(&mut self, id: &str, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let Some(organize) = Organize::current(cx) else { return div().into_any_element() };
        self.watch_proposals(&organize, cx);
        let (proposal, outcome, rules) = {
            let o = organize.read(cx);
            let rules = ::organize::index::rules_path(&o.folder());
            match o.proposal(id) {
                Some((proposal, outcome)) => (Some(proposal.clone()), outcome.cloned(), rules),
                None => (None, None, rules),
            }
        };
        let card = div()
            .id(SharedString::from(format!("proposal-{id}")))
            .w_full()
            .flex()
            .flex_col()
            .rounded(px(8.))
            .border_1()
            .border_color(pal.border)
            .bg(pal.surface)
            .text_size(px(13.));
        let Some(proposal) = proposal else {
            return card
                .px(px(12.))
                .py(px(10.))
                .text_color(pal.muted_foreground)
                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(pal.foreground).child("Proposed changes"))
                .child("No longer pending: the app restarted before they were applied, so nothing changed.")
                .into_any_element();
        };
        let settled = outcome.is_some();
        let on = proposal.included();
        let header = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .pt(px(10.))
            .pb(px(6.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Proposed changes"))
            .child(div().flex_1())
            .child(div().text_size(px(12.)).text_color(pal.muted_foreground).child(match &outcome {
                Some(outcome) => outcome.label(),
                None => format!("{on} of {} on", proposal.changes.len()),
            }));
        let rows: Vec<AnyElement> =
            proposal.changes.iter().map(|change| self.proposal_row(&proposal, change, settled, &organize, pal)).collect();
        let rule = proposal.rule.clone().map(|rule| {
            let path = rules.clone();
            div()
                .id("proposal-rule")
                .flex()
                .gap(px(8.))
                .mx(px(12.))
                .mt(px(4.))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(6.))
                .bg(pal.foreground.opacity(0.05))
                .text_size(px(12.))
                .text_color(pal.muted_foreground)
                .child("§")
                .child(
                    div().flex_1().min_w_0().flex().flex_wrap().gap(px(4.)).child("Followed").child(
                        div()
                            .id("proposal-rule-link")
                            .text_color(pal.link)
                            .cursor_pointer()
                            .child(format!("Planning rules → {rule}"))
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::OpenNote(path.clone())))),
                    ),
                )
                .into_any_element()
        });
        let footer = (!settled).then(|| {
            let (apply, discard, show) = (organize.clone(), organize.clone(), organize.clone());
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(12.))
                .pt(px(8.))
                .pb(px(10.))
                .child(::ui::Button::new("proposal-apply").label(format!("Apply {on}")).primary().small().disabled(on == 0).on_click(
                    move |_, _, cx| {
                        apply.update(cx, |o, cx| {
                            o.apply_proposal(cx);
                        });
                    },
                ))
                .child(
                    ::ui::Button::new("proposal-discard")
                        .label("Discard")
                        .outline()
                        .small()
                        .on_click(move |_, _, cx| discard.update(cx, |o, cx| o.discard_proposal(cx))),
                )
                .child(div().flex_1())
                .child(::ui::Button::new("proposal-show").label("Show in Today").ghost().small().on_click(move |_, _, cx| {
                    show.update(cx, |_, cx| {
                        let mut state = serde_json::Map::new();
                        state.insert("view".into(), Value::String("today".into()));
                        cx.emit(OrganizeEvent::OpenApplet { kind: "tasks", state });
                    })
                }))
        });
        card.child(header).children(rows).children(rule).children(footer).when(settled, |d| d.pb(px(6.))).into_any_element()
    }

    fn proposal_row(
        &self,
        proposal: &Proposal,
        change: &Change,
        settled: bool,
        organize: &Entity<Organize>,
        pal: ::ui::Colors,
    ) -> AnyElement {
        let number = change.number;
        let organize = organize.clone();
        let when = match (&change.was, &change.now) {
            (Some(was), Some(now)) if was != now => Some((Some(span_text(was, now)), Some(span_text(now, was)))),
            (Some(was), Some(_)) => Some((None, Some(span_text(was, was)))),
            (Some(was), None) => Some((Some(span_text(was, was)), None)),
            (None, Some(now)) => Some((None, Some(span_text(now, now)))),
            (None, None) => None,
        };
        let mut line = div().flex().flex_wrap().items_center().gap(px(4.)).text_size(px(12.)).text_color(pal.muted_foreground);
        if let Some((old, new)) = when {
            if let Some(old) = old {
                line = line.child(div().line_through().child(old));
                if new.is_some() {
                    line = line.child("→");
                }
            }
            if let Some(new) = new {
                line = line.child(div().text_color(pal.foreground).child(new));
            }
        }
        if !change.note.is_empty() {
            line = line.child(format!("· {}", change.note));
        }
        let left_out = !change.included;
        div()
            .id(SharedString::from(format!("proposal-row-{}-{number}", proposal.id)))
            .flex()
            .items_start()
            .gap(px(10.))
            .px(px(12.))
            .py(px(5.))
            .when(left_out, |d| d.opacity(0.55))
            .child(
                div()
                    .flex_none()
                    .mt(px(1.))
                    .size(px(18.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.))
                    .font_weight(FontWeight::BOLD)
                    .bg(if left_out { pal.foreground.opacity(0.1) } else { pal.accent })
                    .text_color(if left_out { pal.muted_foreground } else { pal.background })
                    .child(number.to_string()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().font_weight(FontWeight::MEDIUM).when(left_out, |d| d.line_through()).child(change.title.clone()))
                    .child(line),
            )
            .child(
                ::ui::Checkbox::new(SharedString::from(format!("proposal-check-{}-{number}", proposal.id)))
                    .checked(change.included)
                    .disabled(settled)
                    .tooltip(if change.included { "Leave this change out" } else { "Include this change" })
                    .on_change(move |checked, _, cx| organize.update(cx, |o, cx| o.set_proposal_row(number, *checked, cx))),
            )
            .into_any_element()
    }

    /// What became of this chat's last proposal, added once to the next
    /// message's `<workspace_state>`, so the agent learns it.
    pub(super) fn with_proposal_outcome(&mut self, thread: &str, workspace: Option<String>, cx: &mut Context<Self>) -> Option<String> {
        let Some(organize) = Organize::current(cx) else { return workspace };
        let Some(outcome) = organize.update(cx, |o, _| o.take_outcome(thread)) else { return workspace };
        let line = format!("tasks proposal: {outcome}");
        Some(match workspace {
            Some(text) if !text.trim().is_empty() => format!("{text}\n{line}"),
            _ => line,
        })
    }

    /// The proposal cards' rows' titles and states, for checks.
    pub fn proposal_cards_for_test(&self, cx: &App) -> Vec<(String, Option<String>, Vec<(usize, String, bool)>)> {
        let Some(organize) = Organize::current(cx) else { return Vec::new() };
        let o = organize.read(cx);
        self.rows
            .iter()
            .filter_map(|r| match r {
                Row::Proposal { proposal, .. } => Some(proposal.clone()),
                _ => None,
            })
            .filter_map(|id| {
                o.proposal(&id).map(|(p, outcome)| {
                    (id, outcome.map(Outcome::label), p.changes.iter().map(|c| (c.number, c.title.clone(), c.included)).collect())
                })
            })
            .collect()
    }
}

/// "3:20–4:20", with its day when the other side is on another day.
fn span_text(span: &::organize::proposal::Span, other: &::organize::proposal::Span) -> String {
    if span.date == other.date { span.short() } else { format!("{} {}", ::organize::format::long_day(&span.date), span.short()) }
}
