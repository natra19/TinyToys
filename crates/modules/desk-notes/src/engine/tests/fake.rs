//! A disk that outlives engines, and the bench that drives one of them.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tempfile::TempDir;
use tt_core::AppPaths;
use tt_core::notes::NoteColor;
use tt_core::paths::Environment;
use tt_win::clipboard::{ClipboardError, Content};

use super::desktop::{FakeDesktop, Window, World};
use crate::clipboard::System;
use crate::engine::{Engine, Io, NoteEvent, Options};
use crate::store::{IoFailure, Store, StoreError};
use crate::worker::{Files, Job, Out, Reply};

#[derive(Default)]
pub struct Clip {
    pub content: Option<Content>,
    pub written: Vec<String>,
    pub links: Vec<String>,
}

#[derive(Clone, Default)]
pub struct FakeSystem(pub Arc<Mutex<Clip>>);

impl System for FakeSystem {
    fn read(&mut self) -> Result<Content, ClipboardError> {
        let taken = self.0.lock().expect("clip").content.take();
        taken.ok_or(ClipboardError::Busy)
    }

    fn write_text(&mut self, text: String) -> Result<(), ClipboardError> {
        self.0.lock().expect("clip").written.push(text);
        Ok(())
    }

    fn open_link(&mut self, url: &str) -> bool {
        self.0.lock().expect("clip").links.push(url.to_owned());
        true
    }
}

/// The worker, run by hand.
pub struct FakeIo {
    files: Files<FakeSystem>,
    queue: VecDeque<Job>,
    /// Saves and deletes fail as on a full disk.
    pub full: bool,
    /// Nothing comes back, as with a hung disk.
    pub stuck: bool,
}

impl Io for FakeIo {
    fn post(&mut self, job: Job) {
        self.queue.push_back(job);
    }

    fn wait(&mut self, _: Duration) -> Option<Out> {
        if self.stuck {
            return None;
        }
        let job = self.queue.pop_front()?;
        let failed = match &job {
            Job::Save { id, .. } if self.full => Some(Reply::Saved {
                id: *id,
                result: Err(IoFailure::DiskFull),
            }),
            Job::Trash { id, .. } if self.full => Some(Reply::Trashed {
                id: *id,
                result: Err(StoreError::Io(IoFailure::DiskFull)),
                external: false,
            }),
            _ => None,
        };
        match failed {
            Some(reply) => Some(Out {
                reply: Some(reply),
                count: 0,
            }),
            None => Some(self.files.run(job)),
        }
    }
}

/// The data folder.
pub struct Disk {
    _root: TempDir,
    pub paths: AppPaths,
    pub clip: FakeSystem,
    pub world: Rc<RefCell<World>>,
}

impl Disk {
    pub fn new() -> Disk {
        let root = tempfile::tempdir().expect("temporary folder");
        let environment = Environment {
            data_dir: Some(root.path().into()),
            ..Environment::default()
        };
        let paths = AppPaths::resolve(&environment).expect("paths");
        Disk {
            _root: root,
            paths,
            clip: FakeSystem::default(),
            world: Rc::new(RefCell::new(World::default())),
        }
    }

    /// A started module: its start job done.
    pub fn start(&self) -> Bench<'_> {
        let desktop = FakeDesktop(self.world.clone());
        let io = FakeIo {
            files: Files::new(self.paths.clone(), self.clip.clone()),
            queue: VecDeque::new(),
            full: false,
            stuck: false,
        };
        let options = Options {
            color: NoteColor::Straw,
            text_size: 14,
            trash_days: 30,
        };
        let mut bench = Bench {
            disk: self,
            engine: Engine::new(desktop, io, options),
        };
        bench.settle();
        bench
    }

    fn texts(&self, folder: PathBuf) -> Vec<String> {
        let mut texts: Vec<String> = fs::read_dir(folder)
            .into_iter()
            .flatten()
            .map(|e| e.expect("entry").path())
            .filter(|p| p.is_file())
            .map(|p| fs::read_to_string(p).expect("read"))
            .collect();
        texts.sort();
        texts
    }

    /// The bodies of the notes outside Trash.
    pub fn notes(&self) -> Vec<String> {
        bodies(self.texts(self.paths.notes_dir()))
    }

    pub fn trash(&self) -> Vec<String> {
        bodies(self.texts(self.paths.notes_trash_dir()))
    }

    pub fn files(&self) -> Vec<String> {
        self.texts(self.paths.notes_dir())
    }

    /// Any note file.
    pub fn file_named_by_listing(&self) -> PathBuf {
        let store = Store::open(&self.paths).expect("open");
        let listed = store.list().expect("list");
        self.paths.notes_dir().join(format!("{}.md", listed[0].id))
    }

    /// The only note file.
    pub fn file(&self) -> PathBuf {
        let store = Store::open(&self.paths).expect("open");
        let listed = store.list().expect("list");
        assert_eq!(listed.len(), 1);
        self.paths.notes_dir().join(format!("{}.md", listed[0].id))
    }
}

fn bodies(texts: Vec<String>) -> Vec<String> {
    let mut bodies: Vec<String> = texts
        .iter()
        .map(|t| tt_core::notes::Document::parse(t).body)
        .collect();
    bodies.sort();
    bodies
}

pub struct Bench<'a> {
    pub disk: &'a Disk,
    pub engine: Engine<FakeDesktop, FakeIo>,
}

impl Bench<'_> {
    pub fn settle(&mut self) {
        while let Some(out) = self.engine.io.wait(Duration::ZERO) {
            self.engine.receive(out);
        }
    }

    /// Lets `time` pass, running timers and jobs on the way.
    pub fn pass(&mut self, time: Duration) {
        let end = self.disk.world.borrow().now + time;
        loop {
            self.settle();
            match self.engine.next_deadline().filter(|at| *at <= end) {
                Some(at) => {
                    let mut world = self.disk.world.borrow_mut();
                    world.now = world.now.max(at);
                    drop(world);
                    self.engine.tick();
                }
                None => break,
            }
        }
        self.disk.world.borrow_mut().now = end;
    }

    /// The serial of the newest window on screen.
    pub fn serial(&self) -> u64 {
        let world = self.disk.world.borrow();
        *world.windows.keys().next_back().expect("a window")
    }

    pub fn window(&self) -> Window {
        self.disk.world.borrow().windows[&self.serial()].clone()
    }

    pub fn windows(&self) -> usize {
        self.disk.world.borrow().windows.len()
    }

    pub fn event(&mut self, event: NoteEvent) {
        let serial = self.serial();
        // the window holds the text before its event arrives
        if let NoteEvent::TextChanged(text) = &event {
            self.type_unsent(text);
        }
        self.engine.note_event(serial, event);
    }

    pub fn type_text(&mut self, text: &str) {
        self.event(NoteEvent::TextChanged(text.to_owned()));
    }

    /// Typing whose event has not arrived yet: only the window holds it.
    pub fn type_unsent(&mut self, text: &str) {
        let serial = self.serial();
        let mut world = self.disk.world.borrow_mut();
        if let Some(window) = world.windows.get_mut(&serial) {
            window.view.text = text.to_owned();
        }
    }

    /// A new note with this text, saved.
    pub fn note(&mut self, text: &str) {
        self.engine.new_note();
        self.type_text(text);
        self.pass(Duration::from_secs(1));
    }

    pub fn notices(&self) -> Vec<String> {
        self.disk.world.borrow().notices.clone()
    }

    /// How many times the tool's own settings page was asked of the app.
    pub fn settings_asks(&self) -> u32 {
        self.disk.world.borrow().settings_asks
    }
}
