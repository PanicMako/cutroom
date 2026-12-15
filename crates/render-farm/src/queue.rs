use anyhow::{Result, ensure};
use craft_adapter::{App, Endpoint, Intent, Session};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

#[derive(Default, Clone)]
pub struct Control {
    cancelled: Arc<AtomicBool>,
    paused: Arc<(Mutex<bool>, Condvar)>,
}
impl Control {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.pause(false);
    }
    pub fn pause(&self, pause: bool) {
        *self.paused.0.lock().unwrap() = pause;
        if !pause {
            self.paused.1.notify_all();
        }
    }
    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
    pub fn check(&self) -> Result<()> {
        let (paused, notify) = &*self.paused;
        let _resumed = notify
            .wait_while(paused.lock().unwrap(), |p| *p && !self.cancelled())
            .unwrap();
        ensure!(
            !self.cancelled(),
            "Rendering stopped. Resume from your saved storyboard."
        );
        Ok(())
    }
}
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Event {
    pub id: String,
    pub stage: String,
    pub fraction: f32,
}
#[derive(Clone)]
pub struct Queue {
    pub control: Control,
    callback: Arc<dyn Fn(Event) + Send + Sync>,
    workers: usize,
    watch: Option<(String, Endpoint)>,
}
impl Default for Queue {
    fn default() -> Self {
        Self::new(|_| {})
    }
}
impl Queue {
    pub fn new(callback: impl Fn(Event) + Send + Sync + 'static) -> Self {
        Self {
            control: Control::default(),
            callback: Arc::new(callback),
            watch: None,
            workers: crate::concurrency(thread::available_parallelism().map_or(1, usize::from)),
        }
    }
    /// Only the selected, approved preview may target the scratch Video tab.
    /// Other variations and encoders continue in separate headless processes.
    pub fn watch(&mut self, id: &str, editor: Endpoint) -> Result<()> {
        ensure!(
            editor.app == App::Video,
            "Choose a Video tab to follow the preview."
        );
        self.watch = Some((id.into(), editor));
        Ok(())
    }
    pub(crate) fn live(&self, id: &str) -> Option<&Endpoint> {
        self.watch
            .as_ref()
            .filter(|(v, _)| v == id)
            .map(|(_, ep)| ep)
    }
    pub fn event(&self, id: &str, stage: &str, fraction: f32) {
        (self.callback)(Event {
            id: id.to_owned(),
            stage: stage.to_owned(),
            fraction: fraction.clamp(0., 1.),
        });
    }
    pub fn run<T: Sync, R: Send>(
        &self,
        items: &[T],
        f: impl Fn(&T) -> Result<R> + Sync + Send,
    ) -> Result<Vec<R>> {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(self.workers.min(items.len().max(1)))
            .build()?;
        pool.install(|| {
            items
                .par_iter()
                .map(|item| {
                    self.control.check()?;
                    f(item)
                })
                .collect()
        })
    }
    pub(crate) fn command(&self, session: &mut Session, intent: Intent<'_>) -> Result<Value> {
        self.control.check()?;
        session.execute_with(intent, &mut |_| self.control.check())
    }
}
#[test]
fn cancellation_releases_paused_workers() {
    let queue = Queue::default();
    queue.control.pause(true);
    let ctl = queue.control.clone();
    let t = std::thread::spawn(move || queue.run(&[1, 2, 3], |_| Ok(())));
    ctl.cancel();
    assert!(t.join().unwrap().is_err());
}

#[test]
fn live_mode_is_scoped_to_one_video_version() -> Result<()> {
    let mut queue = Queue::default();
    assert!(queue.watch("v1", Endpoint::new(App::Motion, 1)?).is_err());
    queue.watch("v2", Endpoint::new(App::Video, 2)?)?;
    assert!(queue.live("v1").is_none());
    assert_eq!(queue.live("v2").unwrap().app, App::Video);
    Ok(())
}
