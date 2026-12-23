mod view;
use crate::{
    desk::{Desk, Library, PreparedPrompt, Project},
    montage::{Edit, MAX_CUTS, Timeline},
    player::{self, Command, Frame, Player},
};
use gpui::{prelude::*, *};
use std::{cell::Cell, collections::HashMap, path::PathBuf, rc::Rc, sync::Arc};

pub enum Target {
    New,
    Active,
    Existing(Project),
}

impl Target {
    fn load(self, desk: &Desk, files: &[String]) -> anyhow::Result<(Option<Project>, Timeline)> {
        let Self::Existing(mut project) = self else {
            return Ok((None, desk.compose(files, None)?));
        };
        let mut timeline = desk.compose(&project.clips, Some(&project))?;
        project.sequence.get_or_insert_with(|| timeline.cuts().to_vec());
        if !files.is_empty() {
            timeline.append(desk.compose(files, None)?)?;
        }
        Ok((Some(project), timeline))
    }
}

pub enum Event {
    Placed(Vec<String>),
    Saved(Project),
    Library,
    AddClips,
}

impl EventEmitter<Event> for Studio {}

#[derive(Clone, Copy, PartialEq)]
enum Inspector {
    Cut,
    Brief,
    Versions,
}

pub struct Studio {
    desk: Desk,
    inbox: PathBuf,
    inspector: Inspector,
    editor: Option<Editor>,
    busy: Option<&'static str>,
    message: String,
    trim: Rc<Cell<Bounds<Pixels>>>,
    drag: Option<Edit>,
    rename: Option<String>,
}

struct Editor {
    project: Option<Project>,
    title: String,
    format: String,
    brief: String,
    prompt: Option<PreparedPrompt>,
    handed_off: bool,
    timeline: Timeline,
    playback: Option<Playback>,
    position: f64,
    scroll: ScrollHandle,
    posters: HashMap<String, Arc<Image>>,
    titles: HashMap<String, String>,
    loading: Option<Task<()>>,
    error: Option<String>,
}

struct Playback {
    player: Player,
    frame: Option<Frame>,
    _frames: Task<()>,
}

fn preview_position(cursor: f64, reported: f64, was_paused: bool, paused: bool) -> f64 {
    if was_paused && paused { cursor } else { reported }
}

impl Editor {
    fn new(project: Option<Project>, timeline: Timeline) -> Self {
        let title = project.as_ref().map_or_else(|| "New montage".into(), |p| p.title.clone());
        let format = project.as_ref().map_or_else(|| "montage".into(), |p| p.format.clone());
        Self {
            brief: project.as_ref().map(|p| p.brief.clone()).unwrap_or_default(),
            prompt: None,
            handed_off: false,
            project,
            title,
            format,
            timeline,
            playback: None,
            position: 0.,
            scroll: Default::default(),
            posters: HashMap::new(),
            titles: HashMap::new(),
            loading: None,
            error: None,
        }
    }

    fn dirty(&self) -> bool {
        self.project.as_ref().is_none_or(|p| {
            p.title != self.title
                || p.format != self.format
                || p.brief != self.brief
                || p.sequence.as_deref() != Some(self.timeline.cuts())
        })
    }

    fn send(&mut self, command: Command) {
        if let Some(p) = &mut self.playback {
            p.player.send(command);
        }
    }

    fn seek(&mut self, at: f64) {
        self.position = at.clamp(0., self.timeline.duration());
        self.send(Command::Seek(self.position));
        self.follow();
    }

    fn follow(&mut self) {
        let i = self.timeline.locate(self.position);
        if i != self.timeline.selected() {
            self.timeline.select(i);
            self.scroll.scroll_to_item(i);
        }
    }

    fn unload(&mut self, cx: &mut App) {
        if let Some(f) = self.playback.take().and_then(|p| p.frame) {
            cx.drop_image(f.pixels, None);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum AfterSave {
    Stay,
    Copy,
    Brief,
    Library,
    Export,
}

#[derive(Clone, Copy)]
enum StudioAction {
    Back,
    AddClips,
    Inspect(Inspector),
    SetFormat(&'static str),
    ReviewPrompt,
    CopyPrompt,
    SendT3,
    Select(usize),
    Rename,
    Save,
    Export,
    Toggle,
    Home,
    Step(f64),
    Change(Edit),
    In,
    Out,
    Discard,
    Copy,
    CopyPath(usize),
    OpenVersion(usize),
}

impl Studio {
    pub fn new(desk: Desk) -> Self {
        Self {
            desk,
            inbox: PathBuf::new(),
            inspector: Inspector::Cut,
            editor: None,
            busy: None,
            message: String::new(),
            trim: Default::default(),
            drag: None,
            rename: None,
        }
    }

    pub fn active(&self) -> Option<&str> {
        self.editor.as_ref().map(|e| e.title.as_str())
    }

    pub fn editing(&self, project: &Project) -> bool {
        self.editor.as_ref().and_then(|e| e.project.as_ref()).is_some_and(|p| p.id == project.id)
    }

    pub fn busy(&self) -> bool {
        self.busy.is_some()
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn pause(&mut self, cx: &mut Context<Self>) {
        self.finish_name();
        self.drag = None;
        if let Some(e) = &mut self.editor {
            e.send(Command::Pause);
        }
        cx.notify();
    }

    pub fn compose(&mut self, target: Target, files: Vec<String>, library: &Library, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        self.pause(cx);
        self.message.clear();
        let target = match target {
            Target::Existing(p) if self.editing(&p) => Target::Active,
            target => target,
        };
        let append = matches!(target, Target::Active);
        if append {
            if self.editor.is_none() {
                self.message = "Open a montage before adding clips.".into();
                return;
            }
            if files.is_empty() {
                return;
            }
        } else if self.editor.as_ref().is_some_and(Editor::dirty) {
            self.message = "Save or discard this montage before opening another.".into();
            return;
        }
        self.busy = Some("Reading clip durations…");
        let inbox = library.inbox.clone();
        let titles: HashMap<_, _> = library
            .clips
            .iter()
            .filter(|c| {
                files.contains(&c.file) || matches!(&target, Target::Existing(p) if p.clips.contains(&c.file))
            })
            .map(|c| (c.file.clone(), c.title()))
            .collect();
        let desk = self.desk.clone();
        let request = cx.background_spawn(async move { (target.load(&desk, &files), files) });
        cx.spawn(async move |this, cx| {
            let (result, files) = request.await;
            let _ = this.update(cx, |studio, cx| {
                studio.busy = None;
                let result = result.and_then(|(project, timeline)| {
                    if append {
                        return studio.editor.as_mut().unwrap().timeline.append(timeline);
                    }
                    if let Some(e) = &mut studio.editor {
                        e.unload(cx);
                    }
                    studio.editor = Some(Editor::new(project, timeline));
                    Ok(())
                });
                match result {
                    Ok(()) => {
                        studio.inbox = inbox;
                        studio.editor.as_mut().unwrap().titles.extend(titles);
                        studio.inspector = Inspector::Cut;
                        studio.load_posters(cx);
                        studio.preview(cx);
                        if !files.is_empty() {
                            cx.emit(Event::Placed(files));
                        }
                    }
                    Err(err) => studio.message = err.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_posters(&mut self, cx: &mut Context<Self>) {
        let e = self.editor.as_mut().unwrap();
        let mut files = Vec::new();
        for cut in e.timeline.cuts() {
            if !e.posters.contains_key(&cut.file) && !files.contains(&cut.file) {
                files.push(cut.file.clone());
            }
        }
        let desk = self.desk.clone();
        e.loading = Some(cx.spawn(async move |this, cx| {
            for file in files {
                let desk = desk.clone();
                let name = file.clone();
                let Ok(bytes) = cx.background_spawn(async move { desk.poster(&name) }).await else {
                    continue;
                };
                if this
                    .update(cx, |studio, cx| {
                        if let Some(e) = &mut studio.editor {
                            e.posters.insert(file, Arc::new(Image::from_bytes(ImageFormat::Jpeg, bytes)));
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    fn preview(&mut self, cx: &mut Context<Self>) {
        let e = self.editor.as_mut().unwrap();
        e.unload(cx);
        e.position = e.timeline.offset(e.timeline.selected());
        e.scroll.scroll_to_item(e.timeline.selected());
        e.error = None;
        let (player, updates) = player::open(self.desk.preview(&e.timeline), e.position);
        let frames = cx.spawn(async move |this, cx| {
            while let Ok(update) = updates.recv().await {
                if this
                    .update(cx, |studio, cx| {
                        let Some(e) = &mut studio.editor else { return };
                        let Some(p) = &mut e.playback else { return };
                        match update {
                            Err(err) => e.error = Some(err),
                            Ok(frame) => {
                                e.position = preview_position(
                                    e.position,
                                    p.player.position(&frame).clamp(0., e.timeline.duration()),
                                    p.frame.as_ref().is_none_or(|last| last.paused),
                                    frame.paused,
                                );
                                if let Some(old) = p.frame.take()
                                    && old.pixels.id != frame.pixels.id
                                {
                                    cx.drop_image(old.pixels, None);
                                }
                                p.frame = Some(frame);
                                e.follow();
                            }
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        e.playback = Some(Playback { player, frame: None, _frames: frames });
    }

    fn change(&mut self, edit: Edit, cx: &mut Context<Self>) {
        if self.editor.as_mut().unwrap().timeline.edit(edit) {
            self.preview(cx);
        }
    }

    fn library(&mut self, cx: &mut Context<Self>) {
        if let Some(mut e) = self.editor.take() {
            e.unload(cx)
        }
        self.message.clear();
        cx.emit(Event::Library);
        self.rename = None;
        self.drag = None;
    }

    fn save(&mut self, after: AfterSave, cx: &mut Context<Self>) {
        let e = self.editor.as_mut().unwrap();
        e.send(Command::Pause);
        if !e.dirty() && after != AfterSave::Copy {
            self.saved(after, cx);
            return;
        }
        let desk = self.desk.clone();
        let (project, title) = if after == AfterSave::Copy {
            (None, format!("{} copy", e.title.chars().take(195).collect::<String>()))
        } else {
            (e.project.clone(), e.title.clone())
        };
        let cuts = e.timeline.cuts().to_vec();
        let format = e.format.clone();
        let brief = e.brief.clone();
        self.busy = Some("Saving…");
        let request =
            cx.background_spawn(async move { desk.save(project.as_ref(), &title, &format, &brief, &cuts) });
        cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |studio, cx| {
                studio.busy = None;
                match result {
                    Ok(p) => {
                        let e = studio.editor.as_mut().unwrap();
                        e.title = p.title.clone();
                        e.format = p.format.clone();
                        e.project = Some(p.clone());
                        cx.emit(Event::Saved(p));
                        if e.dirty() {
                            studio.message = "Restart the updated Pépite service to save the brief.".into();
                        } else {
                            studio.saved(after, cx);
                        }
                    }
                    Err(err) => studio.message = format!("Could not save. {err}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn saved(&mut self, after: AfterSave, cx: &mut Context<Self>) {
        match after {
            AfterSave::Stay | AfterSave::Copy => self.message = "Project saved".into(),
            AfterSave::Brief => {
                let project = self.editor.as_ref().unwrap().project.clone().unwrap();
                let desk = self.desk.clone();
                self.busy = Some("Preparing prompt…");
                let request = cx.background_spawn(async move { desk.prompt(&project) });
                cx.spawn(async move |this, cx| {
                    let result = request.await;
                    let _ = this.update(cx, |studio, cx| {
                        studio.busy = None;
                        match result {
                            Ok(prepared) => {
                                let e = studio.editor.as_mut().unwrap();
                                e.prompt = Some(prepared);
                                e.handed_off = false;
                            }
                            Err(err) => studio.message = format!("Could not prepare prompt. {err}"),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            AfterSave::Library => self.library(cx),
            AfterSave::Export => {
                let project = self.editor.as_ref().unwrap().project.clone().unwrap();
                let desk = self.desk.clone();
                self.busy = Some("Exporting MP4…");
                let request = cx.background_spawn(async move { desk.render(&project) });
                cx.spawn(async move |this, cx| {
                    let result = request.await;
                    let _ = this.update(cx, |studio, cx| {
                        studio.busy = None;
                        studio.message = match result {
                            Ok(file) => {
                                let p = studio.editor.as_mut().unwrap().project.as_mut().unwrap();
                                if !p.versions.contains(&file) {
                                    p.versions.insert(0, file.clone());
                                }
                                cx.emit(Event::Saved(p.clone()));
                                studio.inspector = Inspector::Versions;
                                format!("Exported {file}")
                            }
                            Err(e) => format!("Export failed. {e}"),
                        };
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }

    fn handoff(&mut self, action: &'static str, cx: &mut Context<Self>) {
        let Some(e) = &mut self.editor else { return };
        let Some(prepared) = e.prompt.clone() else { return };
        if action == "copy" {
            cx.write_to_clipboard(ClipboardItem::new_string(prepared.prompt.clone()));
            if e.handed_off {
                self.message = "Prompt copied".into();
                cx.notify();
                return;
            }
        } else if e.handed_off {
            return;
        }
        e.handed_off = true;
        self.busy = Some(if action == "t3" { "Sending to T3…" } else { "Recording copy…" });
        let desk = self.desk.clone();
        let request = cx.background_spawn(async move { desk.handoff(&prepared, action) });
        cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |studio, cx| {
                studio.busy = None;
                match result {
                    Ok(entry) => {
                        if let Some(e) = &mut studio.editor
                            && let Some(p) = &mut e.project
                        {
                            p.history.insert(0, entry);
                            cx.emit(Event::Saved(p.clone()));
                        }
                        studio.message = if action == "t3" {
                            "Sent to T3. Follow the edit there; renders appear under Versions.".into()
                        } else {
                            "Prompt copied and recorded".into()
                        };
                    }
                    Err(err) => {
                        if let Some(e) = &mut studio.editor {
                            e.handed_off = false;
                        }
                        studio.message = if action == "copy" {
                            format!("Copied. Could not record version: {err}")
                        } else {
                            format!("Handoff failed. {err}")
                        };
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn finish_name(&mut self) {
        if let Some(title) = self.rename.take()
            && !title.trim().is_empty()
        {
            self.editor.as_mut().unwrap().title = title.trim().to_owned();
        }
    }

    pub fn can_close(&mut self, cx: &mut Context<Self>) -> bool {
        self.finish_name();
        if self.busy() || self.editor.as_ref().is_some_and(|e| e.dirty()) {
            self.message = "Save or discard this montage before closing.".into();
            cx.notify();
            false
        } else {
            true
        }
    }

    fn act(&mut self, action: StudioAction, cx: &mut Context<Self>) {
        use StudioAction::*;
        if self.busy.is_some() {
            return;
        }
        self.message.clear();
        self.finish_name();
        self.drag = None;
        if let Some(e) = &mut self.editor {
            if !matches!(action, CopyPrompt | SendT3 | Save | Toggle | Home | Step(_) | Select(_)) {
                e.prompt = None;
                e.handed_off = false;
            }
            let t = &e.timeline;
            let at = t.active().start + e.position - t.offset(t.selected());
            match action {
                Back => self.save(AfterSave::Library, cx),
                Save => self.save(AfterSave::Stay, cx),
                Export => self.save(AfterSave::Export, cx),
                Discard => self.library(cx),
                AddClips => {
                    self.pause(cx);
                    cx.emit(Event::AddClips);
                }
                Inspect(tab) => {
                    self.inspector = tab;
                    if tab == Inspector::Brief {
                        e.send(Command::Pause);
                    }
                }
                SetFormat(format) => {
                    e.format = format.into();
                }
                ReviewPrompt => self.save(AfterSave::Brief, cx),
                CopyPrompt => self.handoff("copy", cx),
                SendT3 => self.handoff("t3", cx),
                CopyPath(i) | OpenVersion(i) => {
                    if let Some(p) = &e.project
                        && let Some(file) = p.versions.get(i)
                    {
                        let path = self.inbox.join("studio").join(&p.id).join("renders").join(file);
                        if matches!(action, OpenVersion(_)) {
                            e.send(Command::Pause);
                            cx.open_with_system(&path);
                        } else {
                            cx.write_to_clipboard(ClipboardItem::new_string(path.display().to_string()));
                            self.message = format!("Copied path to {file}");
                        }
                    }
                }
                Copy => self.save(AfterSave::Copy, cx),
                Rename => self.rename = Some(e.title.clone()),
                Toggle => {
                    if e.error.is_some() {
                        self.preview(cx);
                    } else if e.position >= t.duration() - 0.05 {
                        e.seek(0.);
                        e.send(Command::Toggle)
                    } else {
                        e.send(Command::Toggle)
                    }
                }
                Home => e.seek(0.),
                Step(delta) => e.seek(e.position + delta),
                Select(i) => e.seek(t.offset(i)),
                In => self.change(Edit::TrimIn(at), cx),
                Out => self.change(Edit::TrimOut(at), cx),
                Change(edit) => self.change(edit, cx),
            }
        } else if matches!(action, Back) {
            self.library(cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::preview_position;

    #[test]
    fn paused_seek_owns_the_cursor_until_playback_resumes() {
        let seek = preview_position(3., 2., true, true);
        assert_eq!(seek, 3.);
        let playing = preview_position(seek, 3.2, true, false);
        assert_eq!(playing, 3.2);
        let stopped = preview_position(playing, 3.5, false, true);
        assert_eq!(stopped, 3.5);
        assert_eq!(preview_position(stopped, 2., true, true), stopped);
    }
}
