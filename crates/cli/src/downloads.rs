//! Downloads that the page asks for. They run in Backbone, one after the other, so they go on when
//! the page is closed. Only models from the catalog can be asked for.

use crate::{doctor::gib, engine, models, paths, progress::say, recommend, run, start};
use backbone_schemas::*;
use backbone_store::{Progress, Store, StoreError};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// The time left is worked out from the speed of this many last seconds.
const WINDOW: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq)]
enum State {
    Waiting,
    Running,
    Stopped,
    Done,
    Failed(String),
}

struct Entry {
    model: String,
    name: String,
    state: State,
    stop: Arc<AtomicBool>,
    meter: Meter,
}

/// Counts all files of one download together.
#[derive(Default)]
pub struct Meter {
    total: u64,
    /// Bytes of the files before the current one.
    before: u64,
    file: Option<(PathBuf, u64)>,
    done: u64,
    /// When how much was there, about one per second.
    marks: VecDeque<(Instant, u64)>,
}

impl Meter {
    fn show(&mut self, p: Progress, now: Instant) {
        if self.file.as_ref().is_none_or(|(path, _)| *path != p.file.path) {
            self.before += self.file.take().map_or(0, |(_, bytes)| bytes);
            self.file = Some((p.file.path.clone(), p.file.bytes));
            // What an earlier attempt left of this file says nothing about the speed.
            if p.done > 0 {
                self.marks.clear();
            }
        }
        let done = self.before + p.done;
        // A damaged file starts again from nothing.
        if done < self.done {
            self.marks.clear();
        }
        self.done = done;
        if self.marks.back().is_none_or(|(t, _)| now - *t >= Duration::from_secs(1)) {
            self.marks.push_back((now, done));
            while self.marks.len() > 2 && now - self.marks[1].0 >= WINDOW {
                self.marks.pop_front();
            }
        }
    }

    /// Unknown in the first seconds, and while nothing arrives.
    fn seconds_left(&self, now: Instant) -> Option<u64> {
        let (since, first) = self.marks.front()?;
        let (time, came) = ((now - *since).as_secs_f64(), self.done - first);
        let left = self.total.saturating_sub(self.done) as f64;
        (time >= 3.0 && came > 0).then(|| (left * time / came as f64).round() as u64)
    }
}

/// Fetches one model. It looks at the flag to see whether it should stop.
type Fetch = dyn Fn(&str, &Arc<AtomicBool>, &Mutex<List>) -> Result<(), String> + Send + Sync;

#[derive(Default)]
pub struct List {
    entries: Vec<Entry>,
    /// A thread works on the list.
    active: bool,
}

impl List {
    fn running(&mut self) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|e| e.state == State::Running)
    }
}

#[derive(Clone)]
pub struct Downloads {
    list: Arc<Mutex<List>>,
    fetch: Arc<Fetch>,
}

impl Downloads {
    /// Calls `arrived` after each model that is complete.
    pub fn new(catalog: Arc<Catalog>, arrived: impl Fn(&Model) + Send + Sync + 'static) -> Downloads {
        Downloads::with(move |id, stop, list| {
            let (model, variant) = models::by_name(&catalog, id)?;
            fetch(&catalog, model, variant, stop, list)?;
            arrived(model);
            Ok(())
        })
    }

    fn with(
        fetch: impl Fn(&str, &Arc<AtomicBool>, &Mutex<List>) -> Result<(), String> + Send + Sync + 'static,
    ) -> Downloads {
        Downloads { list: Arc::default(), fetch: Arc::new(fetch) }
    }

    /// Puts a model at the end of the list, unless it is there already.
    pub fn start(&self, model: String, name: String) {
        let mut list = self.list.lock().unwrap();
        if let Some(i) = list.entries.iter().position(|e| e.model == model) {
            let e = &list.entries[i];
            let stopping = e.stop.load(Ordering::Relaxed);
            if e.state == State::Waiting || (e.state == State::Running && !stopping) {
                return;
            }
            // One that is still stopping stays, and the new one waits behind it.
            if e.state != State::Running {
                list.entries.remove(i);
            }
        }
        let (stop, meter) = (Arc::default(), Meter::default());
        list.entries.push(Entry { model, name, state: State::Waiting, stop, meter });
        if !list.active {
            list.active = true;
            let this = self.clone();
            thread::spawn(move || this.work());
        }
    }

    /// Stops a download. What has arrived stays on the drive.
    pub fn stop(&self, model: &str) {
        let mut list = self.list.lock().unwrap();
        for e in list.entries.iter_mut().filter(|e| e.model == model) {
            match e.state {
                State::Waiting => e.state = State::Stopped,
                State::Running => e.stop.store(true, Ordering::Relaxed),
                _ => {}
            }
        }
    }

    /// Does something with a model that is not being downloaded, and forgets its earlier downloads. No
    /// download starts meanwhile. `act` gets the names of those that wait or run. `None` when this model
    /// is one of them.
    pub fn while_absent<T>(&self, model: &str, act: impl FnOnce(&[String]) -> T) -> Option<T> {
        let mut list = self.list.lock().unwrap();
        let active = list.entries.iter().filter(|e| matches!(e.state, State::Waiting | State::Running));
        let active: Vec<String> = active.map(|e| e.model.clone()).collect();
        if active.iter().any(|m| m == model) {
            return None;
        }
        let done = act(&active);
        list.entries.retain(|e| e.model != model);
        Some(done)
    }

    fn work(&self) {
        loop {
            let (model, stop) = {
                let mut list = self.list.lock().unwrap();
                let Some(e) = list.entries.iter_mut().find(|e| e.state == State::Waiting) else {
                    list.active = false;
                    return;
                };
                e.state = State::Running;
                (e.model.clone(), e.stop.clone())
            };
            let result = catch_unwind(AssertUnwindSafe(|| (self.fetch)(&model, &stop, &self.list)))
                .unwrap_or_else(|_| Err("the download stopped because of an internal error".into()));
            let state = match result {
                Ok(()) => State::Done,
                Err(_) if stop.load(Ordering::Relaxed) => State::Stopped,
                Err(e) => {
                    say(&e);
                    State::Failed(e)
                }
            };
            let mut list = self.list.lock().unwrap();
            if let Some(e) = list.running() {
                e.state = state;
            }
            // The same model was asked for again while this one stopped.
            let again = list.entries.iter().any(|e| e.model == model && e.state == State::Waiting);
            list.entries.retain(|e| !again || e.model != model || e.state == State::Waiting);
        }
    }

    /// Every download since Backbone started, in order.
    pub fn json(&self) -> Value {
        let list = self.list.lock().unwrap();
        let now = Instant::now();
        let entry = |e: &Entry| {
            let (state, error) = match &e.state {
                State::Waiting => ("waiting", None),
                State::Running if e.stop.load(Ordering::Relaxed) => ("stopping", None),
                State::Running => ("running", None),
                State::Stopped => ("stopped", None),
                State::Done => ("done", None),
                State::Failed(why) => ("failed", Some(why)),
            };
            let left = if state == "running" { e.meter.seconds_left(now) } else { None };
            json!({
                "model": e.model,
                "name": e.name,
                "state": state,
                "bytes": e.meter.total,
                "bytes_done": e.meter.done,
                "seconds_left": left,
                "error": error,
            })
        };
        list.entries.iter().map(entry).collect()
    }
}

fn fetch(
    catalog: &Catalog,
    model: &Model,
    variant: &Variant,
    stop: &Arc<AtomicBool>,
    list: &Mutex<List>,
) -> Result<(), String> {
    let store = Store::new(paths::models()).with_stop(stop.clone());
    let profile = backbone_probe::detect(store.dir()).profile;
    let engine = engine::for_model(&profile, catalog, model, variant);
    let have: u64 = variant.files.iter().filter(|f| store.has_file(f)).map(|f| f.bytes).sum();
    let name = recommend::name(catalog, &model.id, &variant.id);
    if let Some(e) = list.lock().unwrap().running() {
        let total = variant.total_bytes() + engine.missing_bytes(&paths::engines());
        e.meter = Meter { total, before: have, done: have, ..Default::default() };
    }
    let mut show = |p: Progress| {
        if let Some(e) = list.lock().unwrap().running() {
            e.meter.show(p, Instant::now());
        }
    };
    // First, because without it the model is of no use.
    run::engine_with(engine, stop, &mut show)?;
    say(format_args!(
        "Downloading {name}, {} to go. The page asked for it.",
        gib(store.missing_bytes(variant))
    ));
    let free = backbone_probe::free_disk(store.dir());
    store.download(variant, free, &mut show).map_err(|e| match e {
        // The usual text speaks of a command.
        StoreError::Network { message, .. } => {
            format!("The download broke off: {message}. What has arrived is kept.")
        }
        e => e.to_string(),
    })?;
    say(format_args!("{name} is ready. Every file matches its published SHA-256."));
    Ok(())
}

/// What the page can offer: the recommended model for each kind of work, and the smallest one for a
/// first try.
pub fn offers(catalog: &Catalog, store: &Store, plan: &Plan, profile: &Profile) -> Value {
    let offer = |pick: &Pick, id: &str| {
        let (model, variant) = models::by_name(catalog, id).ok()?;
        let recommended = id == format!("{}:{}", pick.model_id, pick.variant_id);
        // The sentence is about the recommended model.
        let warning = (recommended && !pick.fits).then_some(&pick.reason);
        Some(json!({
            "ability": pick.ability,
            "model": id,
            "name": recommend::name(catalog, &model.id, &variant.id),
            "publisher": model.publisher,
            "licence": model.licence.id,
            "licence_url": model.licence.url,
            "usage_policy": model.licence.usage_policy,
            "bytes": variant.total_bytes(),
            "missing_bytes": store.missing_bytes(variant),
            "engine_bytes": engine::for_model(profile, catalog, model, variant).missing_bytes(&paths::engines()),
            "recommended": recommended,
            "warning": warning,
        }))
    };
    let mut out = Vec::new();
    let able = |p: &&Pick| run::engine_for(p.ability).runs_on(&profile.os).is_ok();
    for pick in plan.picks.iter().filter(able) {
        let best = format!("{}:{}", pick.model_id, pick.variant_id);
        out.extend(offer(pick, &best));
        let small = start::SMALL.into_iter().filter(|id| *id != best);
        let mut able = small.filter(|id| {
            models::by_name(catalog, id).is_ok_and(|(m, _)| m.abilities.contains(&pick.ability))
        });
        out.extend(able.next().and_then(|id| offer(pick, id)));
    }
    out.into()
}

/// Why there is nothing to offer for a kind of work, by its name.
pub fn blocked(os: &Os) -> Value {
    let why = |a: Ability| Some((a.to_string(), run::engine_for(a).runs_on(os).err()?.into()));
    Value::Object(Ability::ALL.into_iter().filter_map(why).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use backbone_store::Remote;
    use std::sync::mpsc;

    fn wait(d: &Downloads, what: &str, is: impl Fn(&Value) -> bool) -> Value {
        let start = Instant::now();
        loop {
            let now = d.json();
            if is(&now) {
                return now;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "{what}: {now}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn states(v: &Value) -> Vec<String> {
        let text = |e: &Value| format!("{} {}", e["model"].as_str().unwrap(), e["state"].as_str().unwrap());
        v.as_array().unwrap().iter().map(text).collect()
    }

    /// Each download runs until the test sends its result, or until it is stopped.
    fn downloads() -> (Downloads, mpsc::Sender<Result<(), String>>) {
        let (send, results) = mpsc::channel::<Result<(), String>>();
        let results = Mutex::new(results);
        let d = Downloads::with(move |_, stop, _| {
            loop {
                if stop.load(Ordering::Relaxed) {
                    return Err("whatever".into());
                }
                if let Ok(result) = results.lock().unwrap().recv_timeout(Duration::from_millis(5)) {
                    return result;
                }
            }
        });
        (d, send)
    }

    fn start(d: &Downloads, model: &str) {
        d.start(model.into(), model.to_uppercase());
    }

    #[test]
    fn downloads_wait_for_each_other_and_are_listed_once() {
        let (d, end) = downloads();
        for model in ["a", "b", "a", "b"] {
            start(&d, model);
        }
        wait(&d, "first", |v| states(v) == ["a running", "b waiting"]);
        end.send(Ok(())).unwrap();
        wait(&d, "second", |v| states(v) == ["a done", "b running"]);
        end.send(Err("no luck".into())).unwrap();
        let v = wait(&d, "failure", |v| states(v) == ["a done", "b failed"]);
        assert_eq!(v[1]["error"], "no luck");
        start(&d, "b");
        wait(&d, "again", |v| states(v) == ["a done", "b running"]);
    }

    #[test]
    fn a_stopped_download_can_start_again_at_once() {
        let (d, _end) = downloads();
        start(&d, "a");
        start(&d, "b");
        wait(&d, "first", |v| states(v) == ["a running", "b waiting"]);
        d.stop("b");
        assert_eq!(states(&d.json()), ["a running", "b stopped"]);
        d.stop("a");
        start(&d, "a");
        wait(&d, "again", |v| states(v) == ["b stopped", "a running"]);
        d.stop("a");
        wait(&d, "stopped", |v| states(v) == ["b stopped", "a stopped"]);
        d.stop("nothing");
    }

    #[test]
    fn a_model_that_is_being_downloaded_is_left_alone() {
        let (d, end) = downloads();
        start(&d, "a");
        start(&d, "b");
        wait(&d, "first", |v| states(v) == ["a running", "b waiting"]);
        for model in ["a", "b"] {
            assert_eq!(d.while_absent(model, |_| panic!("it is still coming")), None::<()>);
        }
        assert_eq!(d.while_absent("c", |active| active.join(" ")).unwrap(), "a b");
        d.stop("b");
        end.send(Ok(())).unwrap();
        wait(&d, "done", |v| states(v) == ["a done", "b stopped"]);
        assert_eq!(d.while_absent("b", |active| active.len()), Some(0));
        assert_eq!(states(&d.json()), ["a done"], "it is forgotten");
    }

    #[test]
    fn a_bug_in_one_download_does_not_end_the_others() {
        let d = Downloads::with(|id, _, _| if id == "a" { panic!("on purpose") } else { Ok(()) });
        start(&d, "a");
        start(&d, "b");
        wait(&d, "both", |v| states(v) == ["a failed", "b done"]);
    }

    #[test]
    fn all_files_count_together_and_the_time_left_follows_the_last_seconds() {
        let file = |name: &str, bytes| Remote {
            url: String::new(),
            path: name.into(),
            bytes,
            sha256: String::new(),
        };
        let (one, two) = (file("one", 1000), file("two", 5000));
        let mut m = Meter { total: 6000, ..Default::default() };
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        m.show(Progress { file: &one, done: 500 }, at(0));
        assert_eq!(m.seconds_left(at(1)), None, "too early");
        m.show(Progress { file: &one, done: 1000 }, at(5));
        assert_eq!(m.seconds_left(at(5)), Some(50));
        for s in 6..=40 {
            m.show(Progress { file: &two, done: 100 * (s - 5) }, at(s));
        }
        assert_eq!(m.done, 4500);
        assert_eq!(m.seconds_left(at(40)), Some(15), "100 bytes per second");
        assert!(m.seconds_left(at(80)).unwrap() > 30, "nothing arrives");
        m.show(Progress { file: &two, done: 0 }, at(81));
        assert_eq!((m.done, m.seconds_left(at(90))), (1000, None), "a fresh start");
    }

    #[test]
    fn the_page_offers_the_recommended_model_and_a_small_one() {
        let catalog = crate::catalog();
        let laptop = include_str!("../../../fixtures/profiles/laptop-core-ultra-5-125h.json");
        let mut profile = Profile::from_json(laptop).unwrap();
        let plan = backbone_planner::plan(&profile, &catalog, &Default::default());
        let store = Store::new(std::env::temp_dir().join("backbone-no-models-here"));
        assert_eq!(blocked(&profile.os), json!({}));
        let all = offers(&catalog, &store, &plan, &profile);
        // A Mac that is too old for the engine for pictures.
        (profile.os.family, profile.os.version) = (OsFamily::Macos, Some("15.7.7".into()));
        let fewer = offers(&catalog, &store, &plan, &profile);
        assert!(fewer.as_array().unwrap().iter().all(|o| o["ability"] != "image"), "{fewer}");
        assert!(blocked(&profile.os)["image"].as_str().unwrap().contains("macOS 26"));
        let offers: Vec<_> = all
            .as_array()
            .unwrap()
            .iter()
            .map(|o| (o["ability"].as_str().unwrap(), o["model"].as_str().unwrap(), o["recommended"] == true))
            .collect();
        assert_eq!(
            offers,
            [
                ("text", "qwen3.5-4b:q4_k_m", true),
                ("text", "qwen3.5-0.8b:q4_k_m", false),
                ("vision", "qwen3.5-4b:q4_k_m", true),
                ("vision", "qwen3.5-0.8b:q4_k_m", false),
                ("image", "flux.2-klein-4b:q4_k_m", true),
                ("image", "sdxs-512:q8_0", false),
            ]
        );
    }
}
