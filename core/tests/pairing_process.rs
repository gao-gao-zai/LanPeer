//! Real independent OS processes. The existing integration suite isolates Node
//! instances; this additionally exercises the full pairing and transfer flow with
//! separate runtimes, filesystem roots, DBs, certificates, and process address spaces.
//! The child control protocol is test-only stdin/stdout, never a network service.
use anyhow::{anyhow, Result};
use lanpeer_core::{Config, Node};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    net::{Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

const CHILD_ROOT: &str = "LANPEER_PROCESS_TEST_ROOT";
const PREFIX: &str = "LPTEST ";
fn field<'a>(request: &'a Value, name: &str) -> Result<&'a str> {
    request[name].as_str().ok_or_else(|| anyhow!("invalid fixture field {name}"))
}
fn fixture_bytes() -> Vec<u8> {
    (0..393_217).map(|i| (i % 251) as u8).collect()
}
fn reply(value: Value) {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{PREFIX}{value}").unwrap();
    out.flush().unwrap();
}
async fn handle(node: &Node, root: &Path, request: &Value) -> Result<Value> {
    Ok(match field(request, "command")? {
        "start" => serde_json::to_value(node.start_pairing(field(request,"peer")?,"127.0.0.1",request["port"].as_u64().ok_or_else(||anyhow!("invalid port"))?.try_into()?)?)?,
        "sessions" => serde_json::to_value(node.pairing_sessions())?,
        "decide" => { node.decide_pairing(field(request,"session")?,request["accept"].as_bool().ok_or_else(||anyhow!("invalid decision"))?)?; Value::Null },
        "trusted" => json!(node.snapshot()?.peers.iter().any(|p| p.id == request["peer"].as_str().unwrap_or("") && p.trusted)),
        "send_text" => json!(node.send_text(field(request,"peer")?,"independent process text")?),
        "send_file" => {
            let path=root.join("test-fixture.bin");
            std::fs::write(&path,fixture_bytes())?;
            json!(node.send_file(field(request,"peer")?,path,true).await?)
        },
        "manual_receive" => { let mut cfg=node.snapshot()?.settings; cfg.auto_receive=false; node.settings(cfg)?; Value::Null },
        "offers" => serde_json::to_value(node.snapshot()?.offers)?,
        "approve" => { node.decide_offer(field(request,"message")?,true)?; Value::Null },
        "history" => serde_json::to_value(node.history(field(request,"peer")?,None,30,"")?)?,
        "file_matches" => json!(std::fs::read(node.local_file(field(request,"message")?)?)? == fixture_bytes()),
        _ => return Err(anyhow!("invalid fixture request")),
    })
}
#[test]
fn process_pairing_child() {
    // On the normal test run this fixture entrypoint exits immediately. It only
    // runs when a parent test supplies its dedicated TempDir via child env.
    let Some(root)=std::env::var_os(CHILD_ROOT) else { return; };
    let root=PathBuf::from(root);
    let runtime=tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    runtime.block_on(async {
        let node=Node::start(&root,Config{bind:SocketAddr::new(Ipv4Addr::LOCALHOST.into(),0),discovery:false}).await.unwrap();
        reply(json!({"ready":true,"id":node.id(),"port":node.address().port(),"pid":std::process::id()}));
        let stdin=std::io::stdin();
        for line in stdin.lock().lines() {
            let line=line.unwrap();
            let request:Value=serde_json::from_str(&line).unwrap();
            if request["command"]=="quit" { node.stop(); reply(json!({"ok":true})); return; }
            match handle(&node,&root,&request).await {
                Ok(value)=>reply(json!({"ok":true,"value":value})),
                Err(error)=>reply(json!({"ok":false,"error":error.to_string()})),
            }
        }
        node.stop();
    });
}
struct ProcessNode {
    _root: TempDir,
    child: Child,
    input: ChildStdin,
    output: Receiver<Value>,
    id: String,
    port: u16,
}
impl ProcessNode {
    fn spawn() -> Self {
        let root=tempfile::tempdir().unwrap();
        let mut child=Command::new(std::env::current_exe().unwrap())
            .args(["--exact","process_pairing_child","--nocapture","--test-threads=1"])
            .env(CHILD_ROOT,root.path()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn().unwrap();
        let input=child.stdin.take().unwrap();
        let out=child.stdout.take().unwrap();
        let (tx,output)=mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(std::result::Result::ok) {
                // The Rust harness may print its test name inline before the first
                // response; only parse the explicit, controlled fixture prefix.
                if let Some((_,v))=line.split_once(PREFIX) {
                    if let Ok(value)=serde_json::from_str::<Value>(v) {
                        if tx.send(value).is_err() { break; }
                    }
                }
            }
        });
        let mut process=Self{_root:root,child,input,output,id:String::new(),port:0};
        let ready=process.receive();
        assert_eq!(ready["ready"],true);
        assert_eq!(ready["pid"].as_u64(),Some(process.child.id() as u64));
        process.id=ready["id"].as_str().unwrap().to_owned();
        process.port=ready["port"].as_u64().unwrap() as u16;
        process
    }
    fn receive(&self)->Value { self.output.recv_timeout(Duration::from_secs(15)).expect("isolated process fixture response deadline") }
    fn request(&mut self,request:Value)->Value {
        writeln!(self.input,"{request}").unwrap(); self.input.flush().unwrap(); self.receive()
    }
    fn call(&mut self,request:Value)->Value {
        let response=self.request(request);
        assert_eq!(response["ok"],true,"fixture action failed: {response}");
        response["value"].clone()
    }
    fn trust(&mut self,peer:&str)->bool { self.call(json!({"command":"trusted","peer":peer})).as_bool().unwrap() }
    fn wait_for(&mut self,command:Value,check:impl Fn(&Value)->bool)->Value {
        let deadline=Instant::now()+Duration::from_secs(20);
        loop {
            let value=self.call(command.clone());
            if check(&value) { return value; }
            assert!(Instant::now()<deadline,"isolated process condition not reached");
            thread::sleep(Duration::from_millis(30));
        }
    }
    fn session(&mut self,id:Option<&str>,status:&str)->Value {
        let matches=|s:&Value| id.map_or(true,|id|s["id"]==id) && s["status"]==status;
        self.wait_for(json!({"command":"sessions"}),|list|list.as_array().unwrap().iter().any(matches)).as_array().unwrap().iter().find(|s|matches(s)).unwrap().clone()
    }
    fn quit(&mut self) {
        assert_eq!(self.request(json!({"command":"quit"}))["ok"],true);
        let deadline=Instant::now()+Duration::from_secs(5);
        loop {
            if let Some(status)=self.child.try_wait().unwrap() { assert!(status.success()); return; }
            assert!(Instant::now()<deadline,"isolated process did not stop");
            thread::sleep(Duration::from_millis(20));
        }
    }
}
impl Drop for ProcessNode {
    fn drop(&mut self) {
        let _=self.child.kill(); let _=self.child.wait();
    }
}

#[test]
fn three_os_processes_pair_and_transfer_only_after_both_confirm() {
    let mut a=ProcessNode::spawn();let mut b=ProcessNode::spawn();let mut c=ProcessNode::spawn();
    assert_ne!(a.child.id(),b.child.id());assert_ne!(b.child.id(),c.child.id());assert_ne!(a.child.id(),c.child.id());
    assert_ne!(a.id,b.id);assert_ne!(b.id,c.id);assert_ne!(a.id,c.id);
    let aid=a.id.clone();let bid=b.id.clone();let cid=c.id.clone();
    b.call(json!({"command":"manual_receive"}));
    let start=a.call(json!({"command":"start","peer":bid,"port":b.port}));
    let sa=a.session(start["id"].as_str(),"compare");let sb=b.session(None,"compare");
    assert_eq!(sa["peerId"],bid);assert_eq!(sb["peerId"],aid);
    assert_eq!(sa["code"],sb["code"]);assert_eq!(sa["code"].as_str().unwrap().len(),6);
    assert!(!a.trust(&bid)&&!b.trust(&aid));
    assert_eq!(a.request(json!({"command":"send_text","peer":bid}))["ok"],false);
    // C is a distinct process, not a fake discovery or a mocked transport.
    let third=c.call(json!({"command":"start","peer":bid,"port":b.port}));
    c.session(third["id"].as_str(),"failed");
    assert!(!c.trust(&bid)&&!b.trust(&cid));
    a.call(json!({"command":"decide","session":sa["id"],"accept":true}));
    a.session(sa["id"].as_str(),"waiting");
    assert!(!a.trust(&bid)&&!b.trust(&aid));
    b.call(json!({"command":"decide","session":sb["id"],"accept":true}));
    a.session(sa["id"].as_str(),"paired");b.session(sb["id"].as_str(),"paired");
    assert!(a.trust(&bid)&&b.trust(&aid));assert!(!c.trust(&bid)&&!b.trust(&cid));
    let message=a.call(json!({"command":"send_text","peer":bid}));
    b.wait_for(json!({"command":"history","peer":aid}),|list|list.as_array().unwrap().iter().any(|x|x["message"]["id"]==message && x["message"]["text"]=="independent process text"));
    let file=a.call(json!({"command":"send_file","peer":bid}));
    b.wait_for(json!({"command":"offers"}),|list|list.as_array().unwrap().iter().any(|x|x["id"]==file && x["status"]=="pending"));
    b.call(json!({"command":"approve","message":file}));
    b.wait_for(json!({"command":"history","peer":aid}),|list|list.as_array().unwrap().iter().any(|x|x["message"]["id"]==file && x["localFile"].is_string()));
    assert_eq!(b.call(json!({"command":"file_matches","message":file})),true);
    assert_eq!(a.call(json!({"command":"file_matches","message":file})),true);
    // Bidirectional delivery uses the same newly pinned identities, not the
    // temporary pairing channel. C still cannot send to either unpaired peer.
    let reverse=b.call(json!({"command":"send_text","peer":aid}));
    a.wait_for(json!({"command":"history","peer":bid}),|list|list.as_array().unwrap().iter().any(|x|x["message"]["id"]==reverse));
    assert_eq!(c.request(json!({"command":"send_text","peer":bid}))["ok"],false);
    a.quit();b.quit();c.quit();
}
