use crate::{
    Clipper, Command, Notice, Tab,
    desk::{Desk, MissingMedia, Part},
    ui::{self, GOLD, HOVER, LINE, PANEL, row},
};
use gpui::{prelude::*, *};
use std::{fs::File, path::PathBuf};

#[derive(serde::Deserialize)]
pub(super) struct Anchor {
    pub index: usize,
    pub clock: String,
    pub text: String,
}

pub(super) struct CombatLog {
    pub part: Part,
    pub file: File,
    pub sha256: String,
    pub anchors: Vec<Anchor>,
}

#[derive(Default)]
pub(super) enum Ingest {
    #[default]
    Idle,
    Working(&'static str),
    ConfirmVideo {
        path: PathBuf,
        target: Option<Part>,
        message: String,
    },
    Awaiting(CombatLog),
    Failed(String),
}

impl Ingest {
    pub(super) fn busy(&self) -> bool {
        matches!(self, Self::Working(_) | Self::ConfirmVideo { .. })
    }

    pub(super) fn dismiss(&mut self, tab: Tab) -> bool {
        if matches!(self, Self::Failed(_) | Self::ConfirmVideo { .. })
            || tab == Tab::Clip && matches!(self, Self::Awaiting(_))
        {
            *self = Self::Idle;
            return true;
        }
        false
    }
}

enum Picker {
    Import,
    Relink(Part),
    Log(Part),
}

enum Uploaded {
    Video(Part),
    Log(CombatLog),
    Synced,
}

impl Clipper {
    pub(super) fn import_recording(&mut self, cx: &mut Context<Self>) {
        self.pick_file(Picker::Import, cx);
    }

    pub(super) fn relink_recording(&mut self, part: Part, cx: &mut Context<Self>) {
        if self.keeping.is_none() {
            self.pick_file(Picker::Relink(part), cx);
        }
    }

    pub(super) fn sync_log(&mut self, cx: &mut Context<Self>) {
        let Some(review) = &mut self.current else { return };
        if !review.recording.imported || review.recording.synced() || self.ingest.busy() {
            return;
        }
        review.cancel_probe();
        review.player.send(Command::Pause);
        let part = review.recording.part.clone();
        self.pick_file(Picker::Log(part), cx);
    }

    fn pick_file(&mut self, purpose: Picker, cx: &mut Context<Self>) {
        if self.ingest.busy() {
            return;
        }
        let prompt = match &purpose {
            Picker::Log(_) => "Choose a WoW combat log (.txt)",
            Picker::Relink(_) => "Choose the original recording or its local MP4",
            Picker::Import => "Choose an MP4 or MKV",
        };
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        self.ingest = Ingest::Working(prompt);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let selected = picker
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Cannot open the file picker.")))
                .map_err(|e| {
                    if cfg!(target_os = "linux") {
                        e.context("Cannot open the file picker. Check your desktop portal or install xdg-desktop-portal-gtk.")
                    } else {
                        e
                    }
                })
                .map(|paths| paths.and_then(|mut paths| paths.pop()));
            let _ = this.update(cx, |app, cx| {
                app.ingest = Ingest::Idle;
                match (selected, purpose) {
                    (Ok(Some(path)), Picker::Log(part)) => app.upload(
                        "Reading combat log…",
                        move |desk| desk.preview_log(part, &path).map(Uploaded::Log),
                        cx,
                    ),
                    (Ok(Some(path)), Picker::Import) => app.choose_video(path, None, cx),
                    (Ok(Some(path)), Picker::Relink(part)) => app.choose_video(path, Some(part), cx),
                    (Ok(None), _) => {}
                    (Err(e), _) => app.ingest = Ingest::Failed(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn choose_video(&mut self, path: PathBuf, target: Option<Part>, cx: &mut Context<Self>) {
        if self.ingest.busy() {
            return;
        }
        let mut warnings = Vec::new();
        if let Some(part) = &target
            && let Some(r) = self.library.recordings.iter().find(|r| &r.part == part)
            && r.missing == Some(MissingMedia::Legacy)
        {
            warnings.push(format!(
                "Pépite can’t verify this older import. To keep the saved timing, choose the same recording as “{}”.",
                r.title
            ));
        }
        if self.desk.in_recorder_session(&path) {
            warnings.push("Recorder rotation can delete files here. Keep a backup of the original outside the recording folder.".into());
        }
        if warnings.is_empty() {
            self.copy_video(path, target, cx);
        } else {
            self.ingest = Ingest::ConfirmVideo { path, target, message: warnings.join(" ") };
            cx.notify();
        }
    }

    fn copy_video(&mut self, path: PathBuf, target: Option<Part>, cx: &mut Context<Self>) {
        let status =
            if target.is_some() { "Restoring the local copy…" } else { "Importing a local copy…" };
        self.upload(
            status,
            move |desk| {
                match target {
                    Some(part) => desk.relink_import(part, &path),
                    None => desk.import_video(&path),
                }
                .map(Uploaded::Video)
            },
            cx,
        );
    }

    fn upload(
        &mut self,
        status: &'static str,
        send: impl FnOnce(Desk) -> anyhow::Result<Uploaded> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.ingest = Ingest::Working(status);
        let desk = self.desk.clone();
        let request = cx.background_spawn(async move { send(desk) });
        cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |app, cx| {
                app.ingest = Ingest::Idle;
                match result {
                    Ok(Uploaded::Video(part)) => app.open_import(part, cx),
                    Ok(Uploaded::Log(log)) => app.ingest = Ingest::Awaiting(log),
                    Ok(Uploaded::Synced) => {
                        app.browser.latest = None;
                        app.refreshing = None;
                        app.refresh(cx);
                    }
                    Err(e) => app.ingest = Ingest::Failed(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn adjust_sync_log(&mut self, cx: &mut Context<Self>) {
        if self.ingest.busy() {
            return;
        }
        let Some(review) = &self.current else { return };
        let Some(sync) = &review.recording.sync else { return };
        let Some(time) = self.paused_sync_time(&review.recording.part) else {
            self.notice = Notice::Message("Pause on the matching frame to align the synced log.".into());
            cx.notify();
            return;
        };
        let name = review.recording.part.name().to_owned();
        let revision = sync.revision.clone();
        self.upload(
            "Adjusting combat log sync…",
            move |desk| {
                desk.adjust_log(&name, &revision, time)?;
                Ok(Uploaded::Synced)
            },
            cx,
        );
    }

    pub(super) fn detach_sync_log(&mut self, cx: &mut Context<Self>) {
        if self.ingest.busy() {
            return;
        }
        let Some(review) = &self.current else { return };
        let Some(sync) = &review.recording.sync else { return };
        let name = review.recording.part.name().to_owned();
        let revision = sync.revision.clone();
        self.upload(
            "Detaching combat log…",
            move |desk| {
                desk.detach_log(&name, &revision)?;
                Ok(Uploaded::Synced)
            },
            cx,
        );
    }

    pub(super) fn paused_sync_time(&self, part: &Part) -> Option<f64> {
        let review = self.current.as_ref()?;
        let recording = &review.recording;
        let frame = review.frame.as_ref()?;
        (recording.part == *part
            && recording.imported
            && review.error.is_none()
            && frame.paused
            && frame.position == review.position()
            && frame.position < recording.duration
            && !self.notice.saving())
        .then_some(frame.position)
    }

    fn sync_time(&self, part: &Part) -> Option<f64> {
        let review = self.current.as_ref()?;
        (!review.recording.synced()).then(|| self.paused_sync_time(part)).flatten()
    }

    fn match_event(&mut self, index: usize, cx: &mut Context<Self>) {
        let Ingest::Awaiting(log) = &self.ingest else { return };
        let Some(time) = self.sync_time(&log.part) else { return };
        let Ingest::Awaiting(log) = std::mem::take(&mut self.ingest) else { return };
        self.upload(
            "Syncing combat log…",
            move |desk| {
                desk.attach_log(log, index, time)?;
                Ok(Uploaded::Synced)
            },
            cx,
        );
    }

    pub(super) fn ingest_panel(&self, cx: &Context<Self>) -> Option<Div> {
        let panel =
            row().flex_none().gap_4().px_4().py_2().bg(rgb(PANEL)).border_b_1().border_color(rgb(LINE));
        let close = |title: &'static str| {
            row()
                .id("close-ingest")
                .px_3()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .hover(|d| d.bg(rgb(HOVER)))
                .child(title)
                .on_click(cx.listener(|app, _, _, cx| {
                    app.ingest.dismiss(app.tab);
                    cx.notify();
                }))
        };
        Some(match &self.ingest {
            Ingest::Idle => return None,
            Ingest::Working(status) => panel.child(*status),
            Ingest::ConfirmVideo { path, target, message } => panel
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(message.clone())
                        .child(ui::label(path.to_string_lossy().into_owned()).truncate()),
                )
                .child(close("Cancel"))
                .child(ui::primary(ui::command(
                    "confirm-video",
                    if target.is_some() { "Confirm relink" } else { "Import" },
                    cx,
                    |app, cx| {
                        if let Ingest::ConfirmVideo { path, target, .. } = std::mem::take(&mut app.ingest) {
                            app.copy_video(path, target, cx);
                        }
                    },
                ))),
            Ingest::Failed(error) => panel.child(div().flex_1().child(error.clone())).child(close("Dismiss")),
            Ingest::Awaiting(log) => {
                if self.tab != Tab::Clip {
                    return None;
                }
                if self.current.as_ref().is_none_or(|r| r.recording.part != log.part || r.recording.synced())
                {
                    return Some(
                        panel.child("Recording changed. Choose the log again.").child(close("Dismiss")),
                    );
                };
                let time = self.sync_time(&log.part);
                let instruction = time.map_or_else(
                    || "Pause on a matching event.".to_string(),
                    |t| format!("Paused at {}", ui::precise(t)),
                );
                let events = uniform_list(
                    "sync-events",
                    log.anchors.len(),
                    cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                        let Ingest::Awaiting(log) = &app.ingest else { return Vec::new() };
                        range.map(|i| log.anchors[i].row(time.is_some(), cx)).collect()
                    }),
                )
                .flex_1()
                .h(px((log.anchors.len().min(3) * 28) as f32));
                panel.child(instruction).child(events).child(close("Cancel"))
            }
        })
    }
}

impl Anchor {
    fn row(&self, paused: bool, cx: &Context<Clipper>) -> Stateful<Div> {
        let index = self.index;
        row()
            .id(("sync-event", index))
            .w_full()
            .gap_3()
            .px_2()
            .h(px(28.))
            .rounded_md()
            .child(ui::label(self.clock.clone()))
            .child(div().min_w_0().flex_1().truncate().child(self.text.clone()))
            .when(paused, |d| {
                d.cursor_pointer()
                    .hover(|d| d.bg(rgb(HOVER)))
                    .child(div().text_color(rgb(GOLD)).child("Match"))
                    .on_click(cx.listener(move |app, _, _, cx| app.match_event(index, cx)))
            })
    }
}
