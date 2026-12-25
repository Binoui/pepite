use super::*;
use crate::ingest::Ingest;
use pepite_core::core::startup::find_in_path;

const OPEN: &str = "M3 9V5h6l2 2h10v13H3v-4 M2 13h11m-3-3 3 3-3 3";
const PLAY: &str = "M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0 M10 8l6 4-6 4Z";
const RECORD: &str = "M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0 M16 12a4 4 0 1 1-8 0 4 4 0 0 1 8 0";

impl Clipper {
    pub(super) fn welcome_visible(&self) -> bool {
        self.browser.loaded
            && matches!(self.browser.shelf, Shelf::Saved | Shelf::Recordings)
            && self.library.recordings.is_empty()
            && self.library.clips.is_empty()
            && self.library.projects.is_empty()
            && !self.desk.is_sample()
    }

    pub(super) fn try_sample(&mut self, cx: &mut Context<Self>) {
        if self.ingest.busy() {
            return;
        }
        if let Some(window) = self.browser.sample_window
            && window.update(cx, |_, window, _| window.activate_window()).is_ok()
        {
            return;
        }
        self.ingest = Ingest::Working("Preparing a sample recording…");
        let desk = self.desk.clone();
        let prepare = cx.background_spawn(async move { desk.sample() });
        cx.spawn(async move |this, cx| {
            let open: anyhow::Result<_> = async {
                let sample = prepare.await?;
                this.update(cx, |_, cx| crate::editor_window(sample, cx))?.await
            }
            .await;
            let _ = this.update(cx, |app, cx| {
                app.ingest = match open {
                    Ok(window) => {
                        app.browser.sample_window = Some(window);
                        Ingest::Idle
                    }
                    Err(e) => Ingest::Failed(format!("Cannot open the sample. {e}")),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn welcome(&self, cx: &Context<Self>) -> Div {
        let body = if let Some(help) = &self.browser.recording_setup {
            self.recording_setup(help, cx)
        } else {
            let choice = |title: &'static str,
                          detail: &'static str,
                          glyph,
                          key,
                          run: fn(&mut Self, &mut Context<Self>)| {
                let primary = glyph == OPEN;
                row()
                    .id(title)
                    .h(px(76.))
                    .gap_4()
                    .px_4()
                    .rounded_lg()
                    .border_1()
                    .bg(rgb(if primary { 0x24211c } else { PANEL }))
                    .border_color(rgb(if primary { 0x6d5632 } else { LINE }))
                    .cursor_pointer()
                    .hover(|d| d.border_color(rgb(GOLD)))
                    .child(
                        row()
                            .justify_center()
                            .rounded_md()
                            .size(px(40.))
                            .bg(rgb(if primary { GOLD } else { HOVER }))
                            .child(icon(glyph, 22., if primary { BG } else { LIGHT })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child(title))
                            .child(label(detail).text_size(px(13.))),
                    )
                    .child(label(key).border_1().border_color(rgb(0x454850)).rounded_md().px_2().py_1())
                    .on_click(cx.listener(move |app, _, _, cx| run(app, cx)))
            };
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_size(px(26.))
                        .font_weight(FontWeight::BOLD)
                        .mb_2()
                        .child("Make your first clip"),
                )
                .child(choice(
                    "Open recording",
                    "Choose or drop an MP4 or MKV. Your original stays in place.",
                    OPEN,
                    "Ctrl+I",
                    Self::import_recording,
                ))
                .child(choice(
                    "Try a sample",
                    "Preview and export a WoW double kill in a separate window.",
                    PLAY,
                    "S",
                    Self::try_sample,
                ))
                .child(choice(
                    "Set up recording",
                    "See how to capture games on Linux. Recording is optional.",
                    RECORD,
                    "C",
                    Self::show_recording_setup,
                ))
        };
        div().flex().flex_1().flex_col().items_center().justify_center().child(body.w(px(620.)))
    }

    pub(super) fn show_recording_setup(&mut self, cx: &mut Context<Self>) {
        let settings = self.desk.settings();
        let mut tools = vec!["pepite", "gpu-screen-recorder", "systemd-run", "systemctl"];
        if settings.monitor.is_empty() {
            tools.push("hyprctl");
        }
        let missing: Vec<_> = tools.into_iter().filter(|name| find_in_path(name).is_none()).collect();
        let help = if !cfg!(target_os = "linux") {
            "Background recording requires Linux. You can still import recordings or try the sample here."
                .into()
        } else if !missing.is_empty() {
            format!(
                "Install {} before starting capture. Run the start command in a Hyprland terminal.",
                missing.join(", ")
            )
        } else {
            "Use Hyprland with a systemd user session. Run the command in a terminal to start watching for games.".into()
        };
        self.browser.recording_setup = Some(help);
        cx.notify();
    }

    fn recording_setup(&self, help: &str, cx: &Context<Self>) -> Div {
        let settings = self.desk.settings();
        let mut panel = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                row()
                    .justify_between()
                    .child(div().text_size(px(24.)).font_weight(FontWeight::BOLD).child("Set up recording"))
                    .child(secondary(command("back", "Back", cx, |app, cx| {
                        app.browser.recording_setup = None;
                        cx.notify();
                    }))),
            )
            .child("The recorder captures your screen and game audio while WoW or CS2 runs.")
            .child(
                label(format!("Recordings   ·   {}", settings.sessions.display()))
                    .text_size(px(13.))
                    .truncate(),
            )
            .child(div().text_color(rgb(GOLD)).child(help.to_owned()));
        if cfg!(target_os = "linux") {
            let copy = |text: &'static str, title| {
                row()
                    .gap_3()
                    .px_3()
                    .h(px(50.))
                    .rounded_md()
                    .bg(rgb(PANEL))
                    .child(div().flex_1().child(text))
                    .child(secondary(command(text, title, cx, move |app, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
                        app.notice = Notice::Message("Command copied".into());
                        cx.notify();
                    })))
            };
            panel = panel
                .child(copy("pepite autostart", "Copy start command"))
                .child(copy("systemctl --user stop pepite-recorder", "Copy stop command"))
                .child(label("For automatic capture at login, add exec-once = pepite autostart to your Hyprland config.").text_size(px(13.)));
        }
        panel
    }
}
