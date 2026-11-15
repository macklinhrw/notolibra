//! The developer screen (Applets → System → Agent tools, the `agent-tools`
//! pane kind; D14): every app tool by category with its effect,
//! description and input schema; a runner that calls a tool with JSON
//! arguments through the same host the chats use; and the latest calls.

use super::host::{CallLog, CallRecord, run};
use super::{Call, Category, Effect, Tool, ToolResult, catalogue, find};
use ::ui::{InputEvent, InputState, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{Map, Value};
use ui::StyledExt as _;
use ui::{Badge, Button, EmptyState, ListItem, ScrollableElement as _, SectionHeader, Segmented, TextArea, TextField, Tone, Type};

/// The runner's last answer: the result, and what it took.
struct Answer {
    tool: &'static str,
    result: ToolResult,
    ms: f64,
}

pub struct AgentToolsPane {
    filter: Entity<InputState>,
    args: Entity<TextareaState>,
    selected: &'static str,
    /// 0: Tools, 1: Recent calls.
    tab: usize,
    running: bool,
    answer: Option<Answer>,
    log: Entity<CallLog>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

fn tone(effect: Effect) -> Tone {
    match effect {
        Effect::Reads => Tone::Neutral,
        Effect::Shows => Tone::Accent,
        Effect::Changes => Tone::Warning,
    }
}

/// Arguments to start from: the required ones, as empty values of their type.
fn example(tool: &Tool) -> String {
    let schema = tool.input_schema();
    let mut args = Map::new();
    for name in schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        let kind = schema["properties"][name]["type"].as_str().unwrap_or("string");
        args.insert(
            name.to_owned(),
            match kind {
                "integer" | "number" => Value::from(1),
                "boolean" => Value::Bool(false),
                "array" => Value::Array(Vec::new()),
                _ => Value::String(String::new()),
            },
        );
    }
    serde_json::to_string_pretty(&Value::Object(args)).unwrap_or_else(|_| "{}".into())
}

fn mono(text: impl Into<SharedString>, color: Hsla) -> Div {
    div().font_family(ui::MONO).text_size(px(12.)).line_height(px(18.)).text_color(color).child(text.into())
}

impl AgentToolsPane {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter tools"));
        let first = catalogue().first().map(|t| t.name).unwrap_or("");
        let args = cx.new(|cx| TextareaState::new(window, cx).default_value(find(first).map(example).unwrap_or_default()));
        let log = CallLog::entity(cx);
        let subscriptions = vec![
            cx.subscribe_in(&filter, window, |_, _, event: &InputEvent, _, cx| {
                if let InputEvent::Change = event {
                    cx.notify();
                }
            }),
            cx.observe(&log, |_, _, cx| cx.notify()),
        ];
        AgentToolsPane {
            filter,
            args,
            selected: first,
            tab: 0,
            running: false,
            answer: None,
            log,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    fn select(&mut self, name: &'static str, args: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = name;
        let text = args.or_else(|| find(name).map(example)).unwrap_or_else(|| "{}".into());
        self.args.update(cx, |state, cx| state.set_value(text, window, cx));
        cx.notify();
    }

    /// Runs the selected tool with the arguments typed.
    pub fn run_selected(&mut self, cx: &mut Context<Self>) {
        let Some(tool) = find(self.selected) else { return };
        let Some(vault) = crate::appearance::vault(cx).map(|v| v.to_path_buf()) else { return };
        let text = self.args.read(cx).value().to_string();
        let args = match serde_json::from_str::<Value>(if text.trim().is_empty() { "{}" } else { &text }) {
            Ok(value @ Value::Object(_)) => value,
            Ok(_) | Err(_) => {
                self.answer = Some(Answer {
                    tool: tool.name,
                    result: ToolResult::failed("The arguments must be a JSON object, such as {\"note\": \"Welcome\"}."),
                    ms: 0.,
                });
                cx.notify();
                return;
            }
        };
        self.running = true;
        cx.notify();
        let started = std::time::Instant::now();
        let task = run(Call { name: tool.name.into(), args: super::Args::from_value(&args), vault, chat: None }, cx);
        let name = tool.name;
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let ms = started.elapsed().as_secs_f64() * 1000.;
            let _ = this.update(cx, |this, cx| {
                this.running = false;
                this.answer = Some(Answer { tool: name, result, ms });
                cx.notify();
            });
        })
        .detach();
    }

    /// The runner's last answer (for checks).
    pub fn answer_for_test(&self) -> Option<(String, bool, String)> {
        self.answer.as_ref().map(|a| (a.tool.to_owned(), a.result.success, a.result.text.clone()))
    }

    pub fn show_calls_for_test(&mut self, cx: &mut Context<Self>) {
        self.tab = 1;
        cx.notify();
    }

    pub fn select_for_test(&mut self, name: &str, args: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tool) = find(name) {
            self.tab = 0;
            self.select(tool.name, Some(args.to_owned()), window, cx);
        }
    }

    fn render_list(&self, c: &ui::Colors, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.filter.read(cx).value().to_lowercase();
        let matches = |tool: &Tool| query.is_empty() || tool.name.contains(&query) || tool.description.to_lowercase().contains(&query);
        let mut list = div().flex().flex_col().gap(px(2.)).p(px(8.));
        let mut shown = 0;
        for category in Category::ALL {
            let tools: Vec<&Tool> = catalogue().iter().filter(|t| t.category == category && matches(t)).collect();
            if tools.is_empty() {
                continue;
            }
            shown += tools.len();
            list = list.child(
                div().px(px(8.)).pt(px(10.)).pb(px(2.)).text_style(Type::Caption).text_color(c.muted_foreground).child(format!(
                    "{} · {}",
                    category.label().to_uppercase(),
                    tools.len()
                )),
            );
            for tool in tools {
                let name = tool.name;
                list = list.child(
                    ListItem::new(SharedString::from(format!("tool-{name}")), name)
                        .selected(self.selected == name)
                        .trailing(Badge::new(tool.effect.label()).tone(tone(tool.effect)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.tab = 0;
                            this.select(name, None, window, cx);
                        })),
                );
            }
        }
        if shown == 0 {
            list = list.child(EmptyState::new("No tools match").icon("search"));
        }
        list
    }

    fn render_tool(&self, tool: &'static Tool, c: &ui::Colors, cx: &mut Context<Self>) -> impl IntoElement {
        let schema = serde_json::to_string_pretty(&tool.input_schema()).unwrap_or_default();
        let answer = self.answer.as_ref().filter(|a| a.tool == tool.name);
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .p(px(20.))
            .max_w(px(860.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().font_family(ui::MONO).text_style(Type::Heading).text_color(c.foreground).child(tool.name))
                    .child(Badge::new(tool.category.label()).outline())
                    .child(Badge::new(tool.effect.label()).tone(tone(tool.effect))),
            )
            .child(div().text_style(Type::Body).text_color(c.foreground).child(tool.description))
            .child(div().text_style(Type::Small).text_color(c.muted_foreground).child(format!(
                "Work log: “{}” while it runs, “{}” when done (with the arguments below).",
                (tool.title)(&self.example_args(cx), true),
                (tool.title)(&self.example_args(cx), false)
            )))
            .child(SectionHeader::new("Parameters").overline())
            .child(self.render_parameters(tool, c))
            .child(SectionHeader::new("Try it").overline().description(match tool.effect {
                Effect::Changes => "Runs for real, through the chats' host: this tool changes the vault or the app's data.",
                Effect::Shows => "Runs for real: this tool opens a tab.",
                Effect::Reads => "Runs through the chats' host, as a chat would call it.",
            }))
            .child(TextArea::new(&self.args).height(px(120.)).font_family(ui::MONO))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        Button::new("agent-tools-run")
                            .label(if self.running { "Running…" } else { "Run" })
                            .icon("play")
                            .primary()
                            .disabled(self.running)
                            .on_click(cx.listener(|this, _, _, cx| this.run_selected(cx))),
                    )
                    .when_some(answer, |row, answer| {
                        row.child(Badge::new(if answer.result.success { "Succeeded" } else { "Failed" }).tone(if answer.result.success {
                            Tone::Success
                        } else {
                            Tone::Danger
                        }))
                        .child(div().text_style(Type::Small).text_color(c.muted_foreground).child(format!(
                            "{:.1} ms, {} characters{}",
                            answer.ms,
                            answer.result.text.chars().count(),
                            if answer.result.images.is_empty() {
                                String::new()
                            } else {
                                format!(", {} image(s)", answer.result.images.len())
                            }
                        )))
                    }),
            )
            .when_some(answer, |d, answer| {
                d.child(
                    div().p(px(12.)).rounded(ui::radius::LG).bg(c.surface_sunken).border_1().border_color(c.border).children(
                        answer
                            .result
                            .text
                            .chars()
                            .take(60_000)
                            .collect::<String>()
                            .lines()
                            .map(|line| mono(if line.is_empty() { " ".to_owned() } else { line.to_owned() }, c.foreground))
                            .collect::<Vec<_>>(),
                    ),
                )
            })
            .child(
                SectionHeader::new("Input schema")
                    .overline()
                    .description("As Codex (dynamicTools) and Claude (MCP tools/list) receive it."),
            )
            .child(
                div().p(px(12.)).rounded(ui::radius::LG).bg(c.surface_sunken).border_1().border_color(c.border).children(
                    schema
                        .lines()
                        .map(|line| mono(if line.is_empty() { " ".to_owned() } else { line.to_owned() }, c.foreground).whitespace_nowrap())
                        .collect::<Vec<_>>(),
                ),
            )
    }

    /// The schema's properties as rows: name, type, required, description.
    fn render_parameters(&self, tool: &Tool, c: &ui::Colors) -> AnyElement {
        let schema = tool.input_schema();
        let required: Vec<&str> = schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let Some(properties) = schema["properties"].as_object().filter(|p| !p.is_empty()) else {
            return div().text_style(Type::Small).text_color(c.muted_foreground).child("None.").into_any_element();
        };
        let kind = |p: &Value| match &p["type"] {
            Value::String(t) if p.get("enum").is_some() => format!(
                "{t}: {}",
                p["enum"].as_array().map(|e| e.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" | ")).unwrap_or_default()
            ),
            Value::String(t) => t.clone(),
            Value::Array(ts) => ts.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" | "),
            _ => "any".into(),
        };
        div()
            .flex()
            .flex_col()
            .rounded(ui::radius::LG)
            .border_1()
            .border_color(c.border)
            .children(properties.iter().enumerate().map(|(i, (name, property))| {
                div()
                    .flex()
                    .gap(px(12.))
                    .px(px(12.))
                    .py(px(8.))
                    .when(i > 0, |d| d.border_t_1().border_color(c.border))
                    .child(
                        div()
                            .w(px(190.))
                            .flex_none()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(mono(name.clone(), c.foreground))
                                    .when(required.contains(&name.as_str()), |d| d.child(Badge::new("required").tone(Tone::Accent))),
                            )
                            .child(div().text_style(Type::Caption).text_color(c.muted_foreground).child(kind(property))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_style(Type::Small)
                            .text_color(c.foreground)
                            .child(property["description"].as_str().unwrap_or("").to_owned()),
                    )
            }))
            .into_any_element()
    }

    fn example_args(&self, cx: &App) -> super::Args {
        super::Args::from_value(&serde_json::from_str::<Value>(&self.args.read(cx).value()).unwrap_or(Value::Null))
    }

    fn render_calls(&self, c: &ui::Colors, cx: &mut Context<Self>) -> impl IntoElement {
        let calls: Vec<CallRecord> = self.log.read(cx).calls.iter().rev().cloned().collect();
        let mut list = div().flex().flex_col().gap(px(6.)).p(px(20.)).max_w(px(980.));
        list = list.child(
            SectionHeader::new("Recent calls")
                .description("The latest 200 calls from chats and from this screen, newest first. Click one to load it into the runner."),
        );
        if calls.is_empty() {
            return list.child(EmptyState::new("No calls yet").icon("clock").description("Calls appear here as chats use the tools."));
        }
        for (index, call) in calls.into_iter().enumerate() {
            let ok = call.result.as_ref().is_some_and(|r| r.success);
            let first =
                call.result.as_ref().map(|r| r.text.lines().next().unwrap_or("").chars().take(160).collect::<String>()).unwrap_or_default();
            let from = call.chat.as_ref().map(|c| format!("chat {}", &c[..8.min(c.len())])).unwrap_or_else(|| "this screen".into());
            let args = serde_json::to_string(&call.args).unwrap_or_default();
            let tool = call.tool.clone();
            let pretty = serde_json::to_string_pretty(&call.args).unwrap_or_default();
            list = list.child(
                div()
                    .id(("agent-call", index))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .p(px(10.))
                    .rounded(ui::radius::MD)
                    .border_1()
                    .border_color(c.border)
                    .cursor_pointer()
                    .hover(|s| s.bg(c.surface_sunken))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(found) = find(&tool) {
                            this.tab = 0;
                            this.select(found.name, Some(pretty.clone()), window, cx);
                        }
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(Badge::new(if ok { "ok" } else { "failed" }).tone(if ok { Tone::Success } else { Tone::Danger }))
                            .child(
                                div().font_family(ui::MONO).text_style(Type::BodyStrong).text_color(c.foreground).child(call.tool.clone()),
                            )
                            .child(
                                div()
                                    .text_style(Type::Small)
                                    .text_color(c.muted_foreground)
                                    .child(format!("{} · {from} · {:.1} ms", call.at, call.ms)),
                            ),
                    )
                    .child(mono(args.chars().take(300).collect::<String>(), c.muted_foreground))
                    .child(div().text_style(Type::Small).text_color(c.foreground).child(first)),
            );
        }
        list
    }
}

impl Focusable for AgentToolsPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for AgentToolsPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = ui::colors(cx).clone();
        let count = catalogue().len();
        let header = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(20.))
            .py(px(12.))
            .border_b_1()
            .border_color(c.border)
            .child(div().text_style(Type::Title).text_color(c.foreground).child("Agent tools"))
            .child(
                div()
                    .text_style(Type::Small)
                    .text_color(c.muted_foreground)
                    .child(format!("{count} tools offered to Codex and Claude chats as “{}”", chat_model::instructions::TOOL_NAMESPACE)),
            )
            .child(div().flex_1())
            .child(Segmented::new("agent-tools-tab").segments(["Tools", "Recent calls"]).selected(self.tab).on_change(cx.listener(
                |this, index: &usize, _, cx| {
                    this.tab = *index;
                    cx.notify();
                },
            )));
        let body = if self.tab == 1 {
            div().id("agent-tools-calls").flex_1().min_h_0().overflow_y_scrollbar().child(self.render_calls(&c, cx)).into_any_element()
        } else {
            let detail = match find(self.selected) {
                Some(tool) => self.render_tool(tool, &c, cx).into_any_element(),
                None => EmptyState::new("Choose a tool").into_any_element(),
            };
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .w(px(300.))
                        .flex_none()
                        .flex()
                        .flex_col()
                        .border_r_1()
                        .border_color(c.border)
                        .bg(c.surface_sunken)
                        .child(div().p(px(10.)).child(TextField::new(&self.filter).leading_icon("search").cleanable()))
                        .child(div().id("agent-tools-list").flex_1().min_h_0().overflow_y_scrollbar().child(self.render_list(&c, cx))),
                )
                .child(div().id("agent-tools-detail").flex_1().min_w_0().overflow_y_scrollbar().child(detail))
                .into_any_element()
        };
        div().track_focus(&self.focus).size_full().flex().flex_col().bg(c.surface).child(header).child(body)
    }
}
