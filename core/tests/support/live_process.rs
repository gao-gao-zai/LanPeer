//! Independent-process fixture. Only the parent and each test child share
//! stdin/stdout. All offers, progress, controls and payloads use Node's real
//! transport, stores and per-process TLS identities, all on IPv4 loopback.
use lanpeer_core::{Config, Node};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::Ipv4Addr,
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::watch,
};

const ROOT: &str = "LANPEER_PROGRESS_TEST_ROOT";
const TIMEOUT: Duration = Duration::from_secs(25);
const PREFIX: &str = "RESULT ";
const LOCAL: Ipv4Addr = Ipv4Addr::LOCALHOST;
pub const SIZE: usize = 12 * 1024 * 1024 + 39;

fn reply(value: Value) {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{PREFIX}{value}").unwrap();
    out.flush().unwrap();
}

// Pause the document provider on its first read. This makes preparation
// observable without depending on CPU speed or a multi-gigabyte file.
struct Document {
    ready: Option<mpsc::Sender<()>>,
    resume: mpsc::Receiver<bool>,
    source: std::io::Cursor<Vec<u8>>,
}
impl Read for Document {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if let Some(ready) = self.ready.take() {
            ready.send(()).unwrap();
            if !self.resume.recv_timeout(TIMEOUT).unwrap_or(false) {
                return Err(std::io::Error::other("test provider unavailable"));
            }
        }
        Read::read(&mut self.source, buf)
    }
}
fn content() -> Vec<u8> {
    (0..SIZE).map(|i| (i % 251) as u8).collect()
}

pub async fn child(root: PathBuf) -> anyhow::Result<()> {
    let node = Node::start(
        &root,
        Config {
            bind: (LOCAL, 0).into(),
            discovery: false,
        },
    )
    .await?;
    reply(
        json!({"id":node.id(),"port":node.address().port(),"card":node.pair_code()?,"pid":std::process::id()}),
    );
    let mut pending = None;
    for line in std::io::stdin().lock().lines() {
        let cmd: Value = serde_json::from_str(&line?)?;
        let arg = |i: usize| cmd[i].as_str().unwrap();
        let result = match arg(0) {
            "pair" => {
                node.confirm_pair(arg(1), "127.0.0.1", arg(2))?;
                if let Some(port) = cmd[3].as_u64() {
                    node.update_peer_ip(arg(2), "127.0.0.1", port.try_into()?)?;
                }
                Value::Null
            }
            "manual" => {
                let mut settings = node.snapshot()?.settings;
                settings.auto_receive = !cmd[1].as_bool().unwrap();
                node.settings(settings)?;
                Value::Null
            }
            "group" => {
                json!(node.create_group("transfer group", vec![arg(1).into(), arg(2).into()])?)
            }
            "prepare" => {
                let (ready, first_read) = mpsc::channel();
                let (resume, gate) = mpsc::channel();
                let source = Document {
                    ready: Some(ready),
                    resume: gate,
                    source: std::io::Cursor::new(content()),
                };
                let send = node.clone();
                let to = arg(1).to_owned();
                let name = arg(2).to_owned();
                let task = tokio::spawn(async move { send.send_reader(&to, name, source).await });
                first_read.recv_timeout(TIMEOUT)?;
                assert!(pending.replace((resume, task)).is_none());
                Value::Null
            }
            "fail" => {
                let (gate, task) = pending.take().unwrap();
                gate.send(false)?;
                assert!(task.await?.is_err());
                Value::Null
            }
            "release" => {
                let (gate, task) = pending.take().unwrap();
                gate.send(true)?;
                json!(task.await??)
            }
            "file" => {
                let source = root.join("second.bin");
                std::fs::write(&source, b"second attachment")?;
                json!(node.send_file(arg(1), source, true).await.ok())
            }
            "approve" => {
                node.decide_offer(arg(1), cmd[2].as_bool().unwrap())?;
                Value::Null
            }
            "control" => {
                node.control_transfer(arg(1), arg(2), arg(3))?;
                Value::Null
            }
            "snapshot" => json!(node.snapshot()?),
            "history" => json!(node.history(arg(1), None, 20, "")?),
            "available" => json!(node.local_file(arg(1)).is_ok()),
            "matches" => json!(std::fs::read(node.local_file(arg(1))?)? == content()),
            "stop" => break,
            _ => anyhow::bail!("unexpected fixture operation"),
        };
        reply(result);
    }
    node.stop();
    Ok(())
}

pub struct Device {
    child: Child,
    input: ChildStdin,
    output: mpsc::Receiver<Value>,
    hello: Value,
    _root: TempDir,
}
impl Device {
    pub fn spawn() -> Self {
        let root = tempfile::tempdir().unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "live_transfer",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(ROOT, root.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, output) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Some((_, s)) = line.split_once(PREFIX) {
                    if tx.send(serde_json::from_str(s).unwrap()).is_err() {
                        break;
                    }
                }
            }
        });
        let hello: Value = output.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(hello["pid"], child.id());
        eprintln!("loopback node pid={}", child.id());
        Self {
            child,
            input,
            output,
            hello,
            _root: root,
        }
    }
    pub fn id(&self) -> String {
        self.hello["id"].as_str().unwrap().to_owned()
    }
    pub fn port(&self) -> u16 {
        self.hello["port"].as_u64().unwrap() as u16
    }
    pub fn pair(&mut self, other: &Device, port: Option<u16>) {
        self.call(json!(["pair", other.hello["card"], other.id(), port]));
    }
    pub fn call(&mut self, req: Value) -> Value {
        writeln!(self.input, "{req}").unwrap();
        self.input.flush().unwrap();
        self.output
            .recv_timeout(TIMEOUT)
            .expect("waiting for fixture")
    }
    pub fn wait(&mut self, req: Value, check: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let row = self.call(req.clone());
            if check(&row) {
                return row;
            }
            assert!(Instant::now() < deadline, "timed out on {req}: {row}");
            thread::sleep(Duration::from_millis(35));
        }
    }
}
impl Drop for Device {
    fn drop(&mut self) {
        let _ = writeln!(self.input, "[\"stop\"]");
        for _ in 0..50 {
            if self.child.try_wait().ok().flatten().is_some() {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn child_path() -> Option<PathBuf> {
    std::env::var_os(ROOT).map(PathBuf::from)
}

// Limit only the sender-to-recipient byte stream; relay TLS as opaque bytes.
// A switch to offline closes active streams and prevents fresh connections.
pub async fn slow_link(port: u16) -> (u16, watch::Sender<bool>) {
    let listener = TcpListener::bind((LOCAL, 0)).await.unwrap();
    let local = listener.local_addr().unwrap().port();
    let (offline, state) = watch::channel(false);
    tokio::spawn(async move {
        while let Ok((mut sender, _)) = listener.accept().await {
            let mut switched = state.clone();
            if *switched.borrow_and_update() {
                continue;
            }
            tokio::spawn(async move {
                let Ok(mut recipient) = TcpStream::connect((LOCAL, port)).await else {
                    return;
                };
                let (mut sr, mut sw) = sender.split();
                let (mut rr, mut rw) = recipient.split();
                let forward = async {
                    let mut block = vec![0; 64 * 1024];
                    loop {
                        let n = sr.read(&mut block).await?;
                        if n == 0 {
                            return std::io::Result::Ok(());
                        }
                        rw.write_all(&block[..n]).await?;
                        tokio::time::sleep(Duration::from_millis(12)).await;
                    }
                };
                tokio::select! {
                    _=forward=>(),
                    _=tokio::io::copy(&mut rr,&mut sw)=>(),
                    _=switched.changed()=>(),
                }
            });
        }
    });
    (local, offline)
}
