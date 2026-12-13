mod view;
use crate::{
    Clipper,
    desk::{Clip, Desk, Project},
    montage::{Edit, MAX_CUTS, Timeline},
    player::{self, Command, Frame, Player},
};
use gpui::{prelude::*, *};
use std::{cell::Cell, collections::HashMap, rc::Rc, sync::Arc};

pub struct Studio {
    parent: WeakEntity<Clipper>,
    focus: FocusHandle,
    desk: Desk,
    inbox: std::path::PathBuf,
    clips: Vec<Clip>,
    projects: Vec<Project>,
    posters: HashMap<String, Option<Arc<Image>>>,
    picks: Vec<String>,
    editor: Option<Editor>,
    busy: Option<&'static str>,
    message: String,
    track: Rc<Cell<Bounds<Pixels>>>,
    trim: Rc<Cell<Bounds<Pixels>>>,
    drag: Option<Edit>,
    rename: Option<String>,
}

struct Editor {
    project: Option<Project>,
    title: String,
    timeline: Timeline,
    playback: Option<Playback>,
    position: f64,
    scroll: UniformListScrollHandle,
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
    fn dirty(&self) -> bool {
        self.project
            .as_ref()
            .is_none_or(|p| p.title != self.title || p.sequence.as_deref() != Some(self.timeline.cuts()))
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
            self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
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
    Library,
    Export,
}

#[derive(Clone, Copy)]
enum StudioAction {
    Back,
    Pick(usize),
    All,
    Create,
    Open(usize),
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
    CopyPath,
    Refresh,
}

impl Studio {
    pub fn new(parent: WeakEntity<Clipper>, desk: Desk, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut studio = Self {
            parent,
            focus,
            desk,
            inbox: Default::default(),
            clips: vec![],
            projects: vec![],
            posters: HashMap::new(),
            picks: vec![],
            editor: None,
            busy: None,
            message: String::new(),
            track: Default::default(),
            trim: Default::default(),
            drag: None,
            rename: None,
        };
        studio.refresh(cx);
        studio
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.busy = Some("Loading library…");
        let desk = self.desk.clone();
        let request = cx.background_spawn(async move { desk.library() });
        cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |studio, cx| {
                studio.busy = None;
                match result {
                    Ok(data) => {
                        studio.inbox = data.inbox;
                        studio.clips = data.clips;
                        studio.picks.retain(|file| studio.clips.iter().any(|clip| &clip.file == file));
                        studio.projects =
                            data.projects.into_iter().filter(|p| p.format == "montage").collect();
                        studio.posters.clear();
                    }
                    Err(e) => studio.message = e.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_posters(&mut self, range: std::ops::Range<usize>, cx: &mut Context<Self>) {
        let mut files = vec![];
        for i in range {
            let file = match &self.editor {
                Some(e) => &e.timeline.cuts()[i].file,
                None => &self.clips[i].file,
            };
            if !self.posters.contains_key(file) {
                self.posters.insert(file.clone(), None);
                files.push(file.clone());
            }
        }
        if files.is_empty() {
            return;
        }
        let desk = self.desk.clone();
        cx.spawn(async move |this, cx| {
            for file in files {
                let desk = desk.clone();
                let name = file.clone();
                let result = cx.background_spawn(async move { desk.poster(&name) }).await;
                if this
                    .update(cx, |studio, cx| {
                        if let Ok(bytes) = result {
                            studio
                                .posters
                                .insert(file, Some(Arc::new(Image::from_bytes(ImageFormat::Jpeg, bytes))));
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    fn open(&mut self, project: Option<Project>, cx: &mut Context<Self>) {
        let files = project.as_ref().map_or_else(|| self.picks.clone(), |p| p.clips.clone());
        if files.is_empty() {
            return;
        }
        self.busy = Some("Reading clip durations…");
        let desk = self.desk.clone();
        let request = cx.background_spawn(async move { (desk.compose(&files, project.as_ref()), project) });
        cx.spawn(async move |this, cx| {
            let (timeline, mut project) = request.await;
            let _ = this.update(cx, |studio, cx| {
                studio.busy = None;
                match timeline {
                    Err(e) => studio.message = e.to_string(),
                    Ok(timeline) => {
                        if let Some(p) = &mut project {
                            p.sequence.get_or_insert_with(|| timeline.cuts().to_vec());
                        }
                        let title = project
                            .as_ref()
                            .map(|p| p.title.clone())
                            .unwrap_or_else(|| format!("Montage {}", studio.projects.len() + 1));
                        studio.editor = Some(Editor {
                            project,
                            title,
                            timeline,
                            playback: None,
                            position: 0.,
                            scroll: Default::default(),
                            error: None,
                        });
                        studio.preview(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn preview(&mut self, cx: &mut Context<Self>) {
        let e = self.editor.as_mut().unwrap();
        e.unload(cx);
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
        let e = self.editor.as_mut().unwrap();
        let t = &mut e.timeline;
        if t.edit(edit) {
            e.position = t.offset(t.selected());
            e.scroll.scroll_to_item(t.selected(), ScrollStrategy::Nearest);
            self.preview(cx);
        }
    }

    fn library(&mut self, cx: &mut Context<Self>) {
        if let Some(mut e) = self.editor.take() {
            e.unload(cx)
        }
        self.picks.clear();
        self.rename = None;
        self.drag = None;
    }

    fn save(&mut self, after: AfterSave, cx: &mut Context<Self>) {
        let e = self.editor.as_mut().unwrap();
        e.send(Command::Pause);
        if !e.dirty() {
            self.saved(after, cx);
            return;
        }
        let desk = self.desk.clone();
        let project = e.project.clone();
        let title = e.title.clone();
        let cuts = e.timeline.cuts().to_vec();
        self.busy = Some("Saving…");
        let request = cx.background_spawn(async move { desk.save(project.as_ref(), &title, &cuts) });
        cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |studio, cx| {
                studio.busy = None;
                match result {
                    Ok(p) => {
                        studio.projects.retain(|old| old.id != p.id);
                        studio.projects.insert(0, p.clone());
                        studio.editor.as_mut().unwrap().project = Some(p);
                        studio.saved(after, cx);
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
            AfterSave::Stay => self.message = "Project saved".into(),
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
                                if let Some(row) = studio.projects.iter_mut().find(|row| row.id == p.id) {
                                    *row = p.clone();
                                }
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

    fn finish_name(&mut self) {
        if let Some(title) = self.rename.take()
            && !title.trim().is_empty()
        {
            self.editor.as_mut().unwrap().title = title.trim().to_owned();
        }
    }

    pub fn can_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.editor.is_none() {
            return true;
        }
        self.finish_name();
        if self.busy.is_some() || self.editor.as_ref().is_some_and(|e| e.dirty()) {
            self.message = "Save or discard this montage before closing.".into();
            cx.notify();
            false
        } else {
            true
        }
    }

    fn act(&mut self, action: StudioAction, window: &mut Window, cx: &mut Context<Self>) {
        use StudioAction::*;
        if self.busy.is_some() {
            return;
        }
        self.message.clear();
        self.finish_name();
        self.drag = None;
        if let Some(e) = &mut self.editor {
            let t = &e.timeline;
            let at = t.active().start + e.position - t.offset(t.selected());
            match action {
                Back => self.save(AfterSave::Library, cx),
                Save => self.save(AfterSave::Stay, cx),
                Export => self.save(AfterSave::Export, cx),
                Discard => self.library(cx),
                CopyPath => {
                    if let Some(p) = &e.project
                        && let Some(file) = p.versions.first()
                    {
                        let path = self.inbox.join("studio").join(&p.id).join("renders").join(file);
                        cx.write_to_clipboard(ClipboardItem::new_string(path.display().to_string()));
                        self.message = format!("Copied path to {file}");
                    }
                }
                Copy => {
                    e.project = None;
                    e.title.push_str(" copy");
                    self.save(AfterSave::Stay, cx);
                }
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
                _ => return,
            }
        } else {
            match action {
                Back => {
                    let _ = self.parent.update(cx, |parent, cx| {
                        parent.studio = None;
                        parent.focus.focus(window, cx);
                        parent.refresh(cx);
                        cx.notify();
                    });
                }
                All => {
                    if self.picks.len() == self.clips.len().min(MAX_CUTS) {
                        self.picks.clear()
                    } else {
                        self.picks = self.clips.iter().take(MAX_CUTS).map(|c| c.file.clone()).collect()
                    }
                }
                Pick(i) => {
                    let file = &self.clips[i].file;
                    if let Some(i) = self.picks.iter().position(|f| f == file) {
                        self.picks.remove(i);
                    } else if self.picks.len() < MAX_CUTS {
                        self.picks.push(file.clone())
                    } else {
                        self.message = "Up to 50 clips per montage".into()
                    }
                }
                Create => self.open(None, cx),
                Open(i) => {
                    if let Some(p) = self.projects.get(i) {
                        self.open(Some(p.clone()), cx)
                    }
                }
                Refresh => self.refresh(cx),
                _ => return,
            }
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
