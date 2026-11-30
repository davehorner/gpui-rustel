use crate::{Adapter, Output};
use music_link::{Command, Response};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    path::PathBuf,
    process::{Child, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};
#[derive(Clone, Debug)]
pub struct Config {
    pub executable: PathBuf,
    pub score: PathBuf,
    pub silent: bool,
    pub demo_dir: Option<PathBuf>,
}
fn catalogue(config: &Config) -> std::collections::BTreeMap<String, PathBuf> {
    let mut demos = std::collections::BTreeMap::new();
    let label = config
        .score
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    if config.score.is_file() {
        demos.insert(label, config.score.clone());
    }
    if let Some(directory) = &config.demo_dir
        && let Ok(entries) = std::fs::read_dir(directory)
    {
        for entry in entries.flatten().take(256) {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "strudel")
                && path.is_file()
                && let Some(name) = path.file_name().and_then(|s| s.to_str())
            {
                if demos.values().any(|p| {
                    p == &path
                        || p.canonicalize()
                            .ok()
                            .zip(path.canonicalize().ok())
                            .is_some_and(|(a, b)| a == b)
                }) {
                    continue;
                }
                let name = if demos.contains_key(name) {
                    format!("Demos/{name}")
                } else {
                    name.to_owned()
                };
                demos.insert(name, path);
                if demos.len() >= 64 {
                    break;
                }
            }
        }
    }
    demos
}
fn watch_catalogue(
    config: &Config,
    requests: mpsc::SyncSender<Request>,
    dirty: Arc<AtomicBool>,
) -> Result<notify::RecommendedWatcher, String> {
    use notify::Watcher;
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let relevant = match event {
            Ok(event) => {
                !matches!(event.kind, notify::EventKind::Access(_))
                    && (event.paths.is_empty()
                        || event
                            .paths
                            .iter()
                            .any(|path| path.extension().is_none_or(|ext| ext == "strudel")))
            }
            Err(_) => true,
        };
        if relevant && !dirty.swap(true, Ordering::AcqRel) {
            // If the control queue is full, its next queued request consumes
            // the dirty flag. Never block the OS watcher during shutdown.
            let _ = requests.try_send(Request::CatalogueChanged);
        }
    })
    .map_err(|e| e.to_string())?;
    let mut directories = std::collections::BTreeSet::new();
    if let Some(directory) = &config.demo_dir {
        directories.insert(directory.clone());
    }
    if let Some(directory) = config.score.parent() {
        directories.insert(directory.to_owned());
    }
    for directory in directories {
        watcher
            .watch(&directory, notify::RecursiveMode::NonRecursive)
            .map_err(|e| e.to_string())?;
    }
    Ok(watcher)
}
fn same_score_source(left: &str, right: &str) -> bool {
    left.replace("\r\n", "\n") == right.replace("\r\n", "\n")
}
fn identify_demo(
    snapshot: &mut music_link::Snapshot,
    demos: &std::collections::BTreeMap<String, PathBuf>,
) -> bool {
    if snapshot.source.is_empty() {
        return false;
    }
    if let Some((name, _)) = demos
        .iter()
        .find(|(_, path)| source(path).is_ok_and(|text| same_score_source(&text, &snapshot.source)))
    {
        if snapshot.demo != *name {
            snapshot.demo = name.clone();
            return true;
        }
    }
    false
}
fn source(path: &std::path::Path) -> io::Result<String> {
    let mut value = String::new();
    std::fs::File::open(path)?
        .take(512 * 1024 + 1)
        .read_to_string(&mut value)?;
    if value.len() > 512 * 1024 {
        return Err(io::Error::other("Score exceeds 512 KiB"));
    }
    Ok(value)
}
struct EditorFiles(Vec<PathBuf>);
impl Drop for EditorFiles {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}
fn editor_score(config: &Config, text: &str, files: &mut EditorFiles) -> Result<PathBuf, String> {
    let (path, report) = inspect_score(config, text, files)?;
    if report["valid"] != true {
        return Err(format!(
            "Score rejected: {}",
            report["message"].as_str().unwrap_or("Validation failed")
        ));
    }
    Ok(path)
}
fn inspect_score(
    config: &Config,
    text: &str,
    files: &mut EditorFiles,
) -> Result<(PathBuf, serde_json::Value), String> {
    use std::sync::atomic::AtomicU64;
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    if text.len() > 512 * 1024 {
        return Err("Score exceeds 512 KiB".into());
    }
    let directory = config.score.parent().unwrap_or(std::path::Path::new("."));
    let path = directory.join(format!(
        ".rustel-editor-{}-{}.js",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| e.to_string())?;
    files.0.push(path.clone());
    file.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    drop(file);
    let log = path.with_extension("validation.log");
    let output = std::fs::File::create(&log).map_err(|e| e.to_string())?;
    files.0.push(log.clone());
    let mut command = std::process::Command::new(&config.executable);
    command
        .arg("validate")
        .arg(&path)
        .arg("--json")
        .stdin(Stdio::null())
        .stdout(output.try_clone().map_err(|e| e.to_string())?)
        .stderr(output);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    let began = std::time::Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            let message = source(&log).map_err(|e| e.to_string())?;
            let diagnostics = message
                .lines()
                .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
                .take(128)
                .collect::<Vec<_>>();
            let report = serde_json::json!({"valid":status.success(),"diagnostics":diagnostics,"message":message.chars().take(16384).collect::<String>()});
            return Ok((path, report));
        }
        if began.elapsed() > Duration::from_secs(8) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Score validation timed out; previous score kept".into());
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// A validation-only view of the owned runtime's executable and current score base.
/// It never sends playback commands or installs the checked source.
#[derive(Clone)]
pub struct ScoreValidator {
    config: Arc<std::sync::Mutex<Config>>,
    busy: Arc<AtomicBool>,
    callback: Option<Arc<dyn Fn(&str) -> Result<serde_json::Value, String> + Send + Sync>>,
}
impl ScoreValidator {
    /// Validate with an in-process host while retaining the same bounded job seam.
    pub fn from_callback(
        config: Config,
        callback: impl Fn(&str) -> Result<serde_json::Value, String> + Send + Sync + 'static,
    ) -> Self {
        Self { config: Arc::new(std::sync::Mutex::new(config)), busy: Arc::new(AtomicBool::new(false)), callback: Some(Arc::new(callback)) }
    }
    pub fn validate(&self, text: &str) -> Result<serde_json::Value, String> {
        if self
            .busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err("A Studio validation is already running".into());
        }
        struct Reset(Arc<AtomicBool>);
        impl Drop for Reset {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }
        let _reset = Reset(self.busy.clone());
        if let Some(callback) = &self.callback {
            return callback(text);
        }
        let config = self
            .config
            .lock()
            .map_err(|_| "Runtime validation configuration unavailable")?
            .clone();
        let mut files = EditorFiles(Vec::new());
        let (_, report) = inspect_score(&config, text, &mut files)?;
        Ok(report)
    }
}
/// Replace only our private watched DJ file. Original/demo files are never modified.
fn replace_watched_dj(config:&Config,text:&str)->Result<(),String>{
    if !config.score.file_name().and_then(|s|s.to_str()).is_some_and(|s|s.starts_with(".rustel-editor-"))
        || !source(&config.score).map_err(|e|e.to_string())?.starts_with("// GPUI_DJ_LIVE_V1\n")
        || !text.starts_with("// GPUI_DJ_LIVE_V1\n") {return Err("Live updates require the private owned DJ score".into());}
    use std::sync::atomic::AtomicU64;
    static SERIAL:AtomicU64=AtomicU64::new(0);
    let temp=config.score.with_extension(format!("refresh-{}.tmp",SERIAL.fetch_add(1,Ordering::Relaxed)));
    let result=std::fs::write(&temp,text).and_then(|_|std::fs::rename(&temp,&config.score)).map_err(|e|e.to_string());
    if result.is_err(){let _=std::fs::remove_file(temp);}result
}
fn adapter(
    config: &Config,
    session: &str,
    epoch: u64,
    demos: &std::collections::BTreeMap<String, PathBuf>,
) -> Adapter {
    let mut adapter = Adapter::new(
        session.to_owned(),
        source(&config.score).unwrap_or_default(),
        epoch,
    );
    adapter.snapshot.demos = demos.keys().cloned().collect();
    adapter.snapshot.demo = demos
        .iter()
        .find(|(_, p)| **p == config.score)
        .map(|(n, _)| n.clone())
        .unwrap_or_default();
    adapter
}
enum Request {
    Control(Box<Command>),
    PreparedRefresh(Box<Command>, Result<serde_json::Value,String>),
    Restart,
    CatalogueChanged,
}
struct Process {
    child: Child,
    records: mpsc::Receiver<String>,
    writer: mpsc::SyncSender<serde_json::Value>,
    eof: bool,
}
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
fn read_line(reader: &mut impl BufRead) -> io::Result<Option<String>> {
    let mut bytes = vec![];
    let count = reader
        .take(2 * 1024 * 1024 + 1)
        .read_until(b'\n', &mut bytes)?;
    if count == 0 {
        return Ok(None);
    }
    if count > 2 * 1024 * 1024 {
        return Err(io::Error::other("Rustel protocol line exceeds 2 MiB"));
    }
    String::from_utf8(bytes).map(Some).map_err(io::Error::other)
}
fn start(config: &Config) -> io::Result<Process> {
    let mut command = std::process::Command::new(&config.executable);
    command
        .arg("play")
        .arg(&config.score)
        .args(["--watch", "--ui-events", "--no-update-check"]);
    if config.silent {
        command.args(["--output", "silent"]);
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command.spawn()?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let (tx, records) = mpsc::sync_channel(64);
    let (writer, rx) = mpsc::sync_channel::<serde_json::Value>(64);
    let errors = tx.clone();
    thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        loop {
            match read_line(&mut reader) {
                Ok(Some(line)) => {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    let _ = tx.send(serde_json::json!({"adapter_error":e.to_string()}).to_string());
                    break;
                }
            }
        }
    });
    thread::spawn(move || {
        let mut reader = BufReader::new(stderr);
        while let Ok(Some(line)) = read_line(&mut reader) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&line)
                && (v.get("live_error").is_some() || v.get("error").is_some() || v.get("log").is_some())
                && errors
                    .send(serde_json::json!({"adapter_error":v.get("log").or_else(||v.get("live_error")).and_then(|v|v.get("message")).and_then(|v|v.as_str()).map(str::to_owned).unwrap_or_else(||v.to_string())}).to_string())
                    .is_err()
            {
                break;
            }
        }
    });
    thread::spawn(move || {
        for value in rx {
            if writeln!(stdin, "{value}")
                .and_then(|_| stdin.flush())
                .is_err()
            {
                break;
            }
        }
    });
    Ok(Process {
        child,
        records,
        writer,
        eof: false,
    })
}
pub struct Hosted {
    validator: ScoreValidator,
    requests: mpsc::SyncSender<Request>,
    pub events: mpsc::Receiver<Output>,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Hosted {
    pub fn spawn(config: Config) -> io::Result<Self> {
        let process = start(&config)?;
        let validator = ScoreValidator {
            config: Arc::new(std::sync::Mutex::new(config.clone())),
            busy: Arc::new(AtomicBool::new(false)),
            callback: None,
        };
        let validation_config = validator.config.clone();
        let refresh_validator=validator.clone();
        let (requests, rx) = mpsc::sync_channel(64);
        let (tx, events) = mpsc::sync_channel(64);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let watcher_requests = requests.clone();
        let refresh_requests=requests.clone();
        let thread = thread::Builder::new()
            .name("rustel-supervisor".into())
            .spawn(move || {
                let session = format!(
                    "upstream-{}-{}",
                    std::process::id(),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis()
                );
                let mut config=config;
                let mut editor_files=EditorFiles(Vec::new());
                // Keep the original catalogue root when editor execution switches
                // playback to a private sibling file.
                let catalogue_config=config.clone();
                let catalogue_dirty=Arc::new(AtomicBool::new(false));
                let _catalogue_watcher=match watch_catalogue(&catalogue_config,watcher_requests,catalogue_dirty.clone()) {
                    Ok(watcher)=>Some(watcher),
                    Err(error)=>{let _=tx.try_send(Output::Status(format!("Demo folder watcher unavailable: {error}")));None}
                };
                let mut demos=catalogue(&catalogue_config);
                let mut epoch=1;
                let mut adapter=adapter(&config,&session,epoch,&demos);
                let mut pending_demo=None::<String>;
                let mut preparing_refresh=false;
                let mut pending_refresh=None::<(String,String,String,std::time::Instant)>;
                let mut last_stopped=std::time::Instant::now();
                let mut process = Some(process);
                while !stopped.load(Ordering::Acquire) {
                    for request in rx.try_iter().take(64) {
                        if catalogue_dirty.swap(false,Ordering::AcqRel) {
                            let next=catalogue(&catalogue_config);let changed=next!=demos;
                            demos=next;adapter.snapshot.demos=demos.keys().cloned().collect();
                            let renamed=identify_demo(&mut adapter.snapshot,&demos);
                            if changed||renamed {let _=tx.try_send(Output::Snapshot(Box::new(adapter.snapshot.clone())));}
                        }
                        match request {
                            Request::PreparedRefresh(c,report)=>{
                                preparing_refresh=false;
                                let result=c.validate(&adapter.snapshot).map_err(str::to_owned).and_then(|()|{
                                    let report=report?;
                                    if report["valid"]!=true{return Err(format!("Queue rejected: {}",report["message"]));}
                                    if process.is_none() || adapter.snapshot.transport.as_ref().is_some_and(|t|t.paused){return Err("DJ playback stopped before the queue update was ready".into());}
                                    let text=c.source_refresh.as_ref().ok_or("Missing watched source")?;
                                    let previous=source(&config.score).map_err(|e|e.to_string())?;
                                    replace_watched_dj(&config,text)?;
                                    pending_refresh=Some((c.request.clone(),text.clone(),previous,std::time::Instant::now()));Ok(())
                                });
                                if let Err(message)=result{let _=tx.try_send(Output::Response(Response{request:c.request.clone(),accepted:false,message}));}
                            },
                            Request::CatalogueChanged=>{},
                            Request::Restart => {
                                if let Some(request)=pending_demo.take() {let _=tx.try_send(Output::Response(Response {request,accepted:false,message:"Score load superseded by restart".into()}));}
                                drop(process.take());
                                epoch += 1;
                                adapter = self::adapter(&config,&session,epoch,&demos);
                                match start(&config) {
                                    Ok(p) => process = Some(p),
                                    Err(e) => {
                                        let _ = tx.try_send(Output::Status(e.to_string()));
                                    }
                                }
                            }
                            Request::Control(c) => {
                                let request = c.request.clone();
                                if matches!(c.transport,Some(music_link::TransportCommand::Play)) {
                                    let result=c.validate(&adapter.snapshot).map_err(str::to_owned).and_then(|()| {
                                        let child=start(&config).map_err(|e|e.to_string())?;
                                        process=Some(child);epoch+=1;adapter=self::adapter(&config,&session,epoch,&demos);
                                        pending_demo=Some(request.clone());Ok(())
                                    });
                                    if let Err(message)=result {let _=tx.try_send(Output::Response(Response {request,accepted:false,message}));}
                                    continue;
                                }
                                if let Some(text)=&c.source_refresh {
                                    let result=c.validate(&adapter.snapshot).map_err(str::to_owned).and_then(|()|{
                                        if preparing_refresh || pending_refresh.is_some(){return Err("A live queue update is already pending".into());}
                                        let text=text.clone();let validator=refresh_validator.clone();let sender=refresh_requests.clone();let control=c.clone();
                                        std::thread::Builder::new().name("dj-queue-preflight".into()).spawn(move||{
                                            let report=validator.validate(&text);let _=sender.send(Request::PreparedRefresh(control,report));
                                        }).map_err(|e|e.to_string())?;
                                        preparing_refresh=true;Ok(())
                                    });
                                    if let Err(message)=result{let _=tx.try_send(Output::Response(Response{request,accepted:false,message}));}continue;
                                }
                                if c.tempo.is_some() && let Some(text)=&c.source_update {
                                    // A tempo edit keeps the live process/clock and persists the score.
                                    let result=c.validate(&adapter.snapshot).map_err(str::to_owned).and_then(|()| {
                                        let previous=source(&config.score).map_err(|e|e.to_string())?;
                                        std::fs::write(&config.score,text).map_err(|e|format!("Could not save score tempo: {e}"))?;
                                        // Studio uses a private execution copy. Also save its matching
                                        // named demo, but never overwrite an independently edited file.
                                        if let Some(path)=demos.get(&adapter.snapshot.demo) && *path!=config.score
                                            && source(path).is_ok_and(|original|same_score_source(&original,&previous)) {
                                            std::fs::write(path,text).map_err(|e|format!("Could not save demo tempo: {e}"))?;
                                        }
                                        let mut live=(*c).clone();live.source_update=None;
                                        let value=adapter.encode(live)?;
                                        process.as_ref().ok_or("Runtime stopped".to_owned())?.writer.try_send(value).map_err(|_|"Runtime control queue unavailable".to_owned())
                                    });
                                    if let Err(message)=result {let _=tx.try_send(Output::Response(Response{request,accepted:false,message}));}
                                    continue;
                                }
                                if let Some(text)=&c.source_update {
                                    let result=c.validate(&adapter.snapshot).map_err(str::to_owned).and_then(|()| {
                                        let score=editor_score(&config,text,&mut editor_files)?;
                                        let mut next=config.clone();next.score=score;
                                        let child=start(&next).map_err(|e|e.to_string())?;
                                        drop(process.replace(child));config=next;epoch+=1;
                                        if let Ok(mut current)=validation_config.lock(){*current=config.clone();}
                                        // Resolve identity from the submitted source before any
                                        // startup snapshots can carry the generic Editor label.
                                        demos=catalogue(&catalogue_config);
                                        adapter=self::adapter(&config,&session,epoch,&demos);
                                        adapter.snapshot.demo="Editor".into();
                                        let mut named=adapter.snapshot.clone();named.source=text.clone();
                                        identify_demo(&mut named,&demos);adapter.snapshot.demo=named.demo;
                                        if let Some(previous)=pending_demo.replace(request.clone()) {let _=tx.try_send(Output::Response(Response {request:previous,accepted:false,message:"Score load superseded".into()}));}
                                        Ok(())
                                    });
                                    if let Err(message)=result {let _=tx.try_send(Output::Response(Response {request,accepted:false,message}));}
                                    continue;
                                }
                                if let Some(name)=&c.demo {
                                    let result=c.validate(&adapter.snapshot).map_err(str::to_owned).and_then(|()| {
                                        let score=demos.get(name).ok_or("Unknown demo".to_owned())?;
                                        source(score).map_err(|e|e.to_string())?;
                                        let mut next=config.clone();next.score=score.clone();
                                        let child=start(&next).map_err(|e|e.to_string())?;
                                        drop(process.replace(child));
                                        config=next;epoch+=1;
                                        if let Ok(mut current)=validation_config.lock(){*current=config.clone();}
                                        adapter=self::adapter(&config,&session,epoch,&demos);
                                        if let Some(request)=pending_demo.replace(request.clone()) {
                                            let _=tx.try_send(Output::Response(Response {request,accepted:false,message:"Demo request superseded".into()}));
                                        }
                                        Ok(())
                                    });
                                    if let Err(message)=result {let _=tx.try_send(Output::Response(Response {request,accepted:false,message}));}
                                    continue;
                                }
                                let result = adapter.encode(*c).and_then(|v| {
                                    process
                                        .as_ref()
                                        .ok_or("Runtime stopped; restart it first".to_owned())?
                                        .writer
                                        .try_send(v)
                                        .map_err(|_| "Runtime control queue unavailable".into())
                                });
                                if let Err(message) = result {
                                    let _ = tx.try_send(Output::Response(Response {
                                        request,
                                        accepted: false,
                                        message,
                                    }));
                                }
                            }
                        }
                    }
                    if pending_refresh.as_ref().is_some_and(|(_,_,_,at)|at.elapsed()>Duration::from_secs(4)) {
                        let (request,_,previous,_)=pending_refresh.take().unwrap();
                        let rollback=replace_watched_dj(&config,&previous);
                        let message=if rollback.is_ok(){"Live queue acknowledgement timed out; previous score restored".into()}else{format!("Live queue outcome unknown; rollback failed: {rollback:?}")};
                        let _=tx.try_send(Output::Response(Response{request,accepted:false,message}));
                    }
                    if let Some(p) = &mut process {
                        for _ in 0..64 {
                            let record = match p.records.try_recv() {
                                Ok(record) => record,
                                Err(mpsc::TryRecvError::Empty) => break,
                                Err(mpsc::TryRecvError::Disconnected) => {
                                    p.eof = true;
                                    break;
                                }
                            };
                            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&record)
                                && let Some(error) = value.get("adapter_error")
                            {
                                let _ = tx.try_send(Output::Status(error.as_str().map(str::to_owned).unwrap_or_else(||error.to_string())));
                                continue;
                            }
                            if let Ok(value)=serde_json::from_str::<serde_json::Value>(&record) {
                                if let Some(message)=value.get("live_error").and_then(|v|v.get("message")).and_then(|v|v.as_str()) {
                                    let _=tx.try_send(Output::Status(message.chars().take(4096).collect()));
                                }
                            }
                            if record.contains("\"ui_layout\"") {
                                adapter.set_source(
                                    source(&config.score).unwrap_or_default(),
                                );
                            }
                            match adapter.ingest(&record) {
                                Ok(values) => {
                                    for mut value in values {
                                        if let Output::Snapshot(snapshot)=&mut value {
                                            if record.contains("\"ui_layout\"") {
                                                identify_demo(snapshot,&demos);
                                                adapter.snapshot.demo=snapshot.demo.clone();
                                            }
                                        }
                                        if let Output::Snapshot(snapshot)=&value
                                            && pending_refresh.as_ref().is_some_and(|(_,text,_,_)|snapshot.source==*text) {
                                            let (request,_,_,_)=pending_refresh.take().unwrap();
                                            let _=tx.try_send(Output::Response(Response{request,accepted:true,message:"Live DJ queue installed on the existing clock".into()}));
                                        }
                                        if matches!(&value,Output::Snapshot(s) if s.generation>0 && !s.source.is_empty())
                                            && let Some(request)=pending_demo.take() {
                                            let _=tx.try_send(Output::Response(Response {request,accepted:true,message:String::new()}));
                                        }
                                        let _ = tx.try_send(value);
                                    }
                                }
                                Err(error) => {
                                    let _ = tx.try_send(Output::Status(format!(
                                        "Protocol rejected: {error}"
                                    )));
                                }
                            }
                        }
                        if let Ok(Some(exit)) = p.child.try_wait()
                            && p.eof
                        {
                            let _ = tx.try_send(Output::Status(format!(
                                "Rustel stopped ({exit}); restart runtime to play again"
                            )));
                            drop(process.take());
                            adapter.snapshot.events.clear();
                            adapter.snapshot.transport=Some(music_link::TransportState {paused:true,view_cycle:Some(adapter.snapshot.cycle)});
                            let _=tx.try_send(Output::Snapshot(Box::new(adapter.snapshot.clone())));
                            last_stopped=std::time::Instant::now();
                        }
                    }
                    if process.is_none() && last_stopped.elapsed()>=Duration::from_millis(500) {
                        let _=tx.try_send(Output::Snapshot(Box::new(adapter.snapshot.clone())));
                        last_stopped=std::time::Instant::now();
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                drop(process);
            })?;
        Ok(Self {
            validator,
            requests,
            events,
            stop,
            thread: Some(thread),
        })
    }
    pub fn send(&self, command: Command) -> Result<(), String> {
        self.requests
            .try_send(Request::Control(Box::new(command)))
            .map_err(|_| "Runtime command queue unavailable".into())
    }
    pub fn validator(&self) -> ScoreValidator {
        self.validator.clone()
    }
    pub fn restart(&self) -> Result<(), String> {
        self.requests
            .try_send(Request::Restart)
            .map_err(|_| "Runtime command queue unavailable".into())
    }
}
impl Drop for Hosted {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod catalogue_tests {
    use super::*;
    #[test]
    fn saved_windows_scores_match_mcp_line_endings_without_ignoring_edits() {
        assert!(same_score_source(
            "const a = 1;\r\nnote('c4')\r\n",
            "const a = 1;\nnote('c4')\n"
        ));
        assert!(!same_score_source("note('c4')\r\n", "note('d4')\n"));
        assert!(!same_score_source(
            "console.log('\\r\\n')",
            "console.log('\\n')"
        ));
    }
}

#[cfg(test)]
mod embedded_validation_tests {
    use super::*;
    #[test]
    fn callback_validation_is_exclusive_and_recovers_after_error_without_a_child() {
        let entered = Arc::new(std::sync::Barrier::new(2));
        let release = Arc::new(std::sync::Barrier::new(2));
        let callback_entered = entered.clone();
        let callback_release = release.clone();
        let validator = ScoreValidator::from_callback(Config {
            executable: PathBuf::from("no-child-process-for-embedded-validation"),
            score: PathBuf::from("no-score-file-required"), silent: true, demo_dir: None,
        }, move |source| {
            if source == "hold" {
                callback_entered.wait(); callback_release.wait();
                return Err("invalid score".into());
            }
            Ok(serde_json::json!({"source":source}))
        });
        let worker_validator = validator.clone();
        let worker = thread::spawn(move || worker_validator.validate("hold"));
        entered.wait();
        assert_eq!(validator.validate("other").unwrap_err(), "A Studio validation is already running");
        release.wait();
        assert_eq!(worker.join().unwrap().unwrap_err(), "invalid score");
        assert_eq!(validator.validate("good").unwrap(), serde_json::json!({"source":"good"}));
    }
}
