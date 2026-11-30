//! Dispatch-layer integration coverage: a mock PVE API server (axum)
//! stands in for the cluster so admin-plane arms exercise their real
//! request path — URL shape, envelope unwrap, guard math — without a
//! live cluster.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use serde_json::{json, Value};

/// A PVE 9.2-shaped UPID whose task status this mock resolves to OK.
const UPID_OK: &str = "UPID:lan-pve:0016C602:116DC4AD:6B091185:qemustart:102:root@pam:";

#[derive(Default)]
struct MockState {
    guests: Value,
    current_status: Value,
    config: Value,
    version: Value,
    rrddata: Value,
    agent_osinfo: Value,
    nextid: Value,
    snapshot_list: Value,
    /// Every mutating request the mock saw: ("METHOD /path", body-or-query).
    writes: Vec<(String, String)>,
    /// QGA exec simulation: pid counter + per-pid poll count.
    next_exec_pid: u64,
    exec_polls: std::collections::HashMap<u64, u32>,
    /// Flip to make the backup content route answer empty (hint path test).
    backup_content_empty: bool,
}

fn mock_router(state: Arc<std::sync::Mutex<MockState>>) -> axum::Router {
    use axum::extract::{Path, State};
    use axum::http::StatusCode;
    use axum::routing::get;

    async fn version(State(st): State<Arc<std::sync::Mutex<MockState>>>) -> axum::Json<Value> {
        let v = st.lock().unwrap().version.clone();
        axum::Json(json!({ "data": v }))
    }
    async fn nodes_list() -> axum::Json<Value> {
        axum::Json(json!({ "data": [
            {"node": "lan-pve", "status": "online", "cpu": 0.03, "maxcpu": 32, "mem": 42949672960u64, "maxmem": 98784247808u64, "uptime": 100}
        ] }))
    }
    async fn resources(State(st): State<Arc<std::sync::Mutex<MockState>>>) -> axum::Json<Value> {
        let v = st.lock().unwrap().guests.clone();
        axum::Json(json!({ "data": v }))
    }
    async fn guest_current(
        State(st): State<Arc<std::sync::Mutex<MockState>>>,
        Path((node, ty, vmid)): Path<(String, String, u32)>,
    ) -> axum::Json<Value> {
        let st = st.lock().unwrap();
        let mut v = st.current_status.clone();
        if let Some(obj) = v.as_object_mut() {
            obj.insert("node".into(), json!(node));
            obj.insert("vmid".into(), json!(vmid));
            obj.insert("_ty".into(), json!(ty));
        }
        axum::Json(json!({ "data": v }))
    }
    async fn guest_config(State(st): State<Arc<std::sync::Mutex<MockState>>>) -> axum::Json<Value> {
        let v = st.lock().unwrap().config.clone();
        axum::Json(json!({ "data": v }))
    }
    async fn rrddata(State(st): State<Arc<std::sync::Mutex<MockState>>>) -> axum::Json<Value> {
        let v = st.lock().unwrap().rrddata.clone();
        axum::Json(json!({ "data": v }))
    }
    async fn agent_osinfo(State(st): State<Arc<std::sync::Mutex<MockState>>>) -> axum::Json<Value> {
        let v = st.lock().unwrap().agent_osinfo.clone();
        axum::Json(json!({ "data": v }))
    }
    async fn nextid(State(st): State<Arc<std::sync::Mutex<MockState>>>) -> axum::Json<Value> {
        let v = st.lock().unwrap().nextid.clone();
        axum::Json(json!({ "data": v }))
    }
    async fn snapshots(State(st): State<Arc<std::sync::Mutex<MockState>>>) -> axum::Json<Value> {
        let v = st.lock().unwrap().snapshot_list.clone();
        axum::Json(json!({ "data": v }))
    }
    /// A write endpoint that always 403s: proves the Forbidden path flows
    /// through the dispatch as an error string.
    async fn forbidden_write() -> (StatusCode, axum::Json<Value>) {
        (
            StatusCode::FORBIDDEN,
            axum::Json(json!({"errors": {"perm": "not allowed"}})),
        )
    }
    /// Record a mutating request and answer with a task UPID (the PVE shape
    /// for long tasks); its task status resolves OK. Body and query string
    /// are recorded so tests assert what actually reached the API.
    async fn write_with_body(
        State(st): State<Arc<std::sync::Mutex<MockState>>>,
        method: axum::http::Method,
        uri: axum::http::Uri,
        body: axum::body::Bytes,
    ) -> axum::Json<Value> {
        let mut st = st.lock().unwrap();
        let query = uri.query().unwrap_or("").to_string();
        let body = String::from_utf8_lossy(&body).to_string();
        let recorded = if query.is_empty() {
            body
        } else {
            format!("{body}?{query}")
        };
        st.writes
            .push((format!("{} {}", method, uri.path()), recorded));
        axum::Json(json!({ "data": UPID_OK }))
    }
    async fn write_no_body(
        State(st): State<Arc<std::sync::Mutex<MockState>>>,
        method: axum::http::Method,
        uri: axum::http::Uri,
    ) -> axum::Json<Value> {
        let mut st = st.lock().unwrap();
        let query = uri.query().unwrap_or("").to_string();
        st.writes
            .push((format!("{} {}", method, uri.path()), query));
        axum::Json(json!({ "data": UPID_OK }))
    }
    async fn task_status_ok() -> axum::Json<Value> {
        axum::Json(json!({ "data": { "exitstatus": "OK" } }))
    }
    async fn task_log_empty() -> axum::Json<Value> {
        axum::Json(json!({ "data": [] }))
    }
    async fn firewall_rules() -> axum::Json<Value> {
        axum::Json(json!({ "data": [
            {"pos": 0, "action": "ACCEPT", "type": "in", "dport": "22", "proto": "tcp", "comment": "ssh"}
        ] }))
    }
    async fn backup_content(
        State(st): State<Arc<std::sync::Mutex<MockState>>>,
    ) -> axum::Json<Value> {
        let empty = st.lock().unwrap().backup_content_empty;
        if empty {
            return axum::Json(json!({ "data": [] }));
        }
        axum::Json(json!({ "data": [
            {"volid": "local:backup/vzdump-lxc-140-2026_11_28-10_00_00.tar.zst", "vmid": 140, "size": 123456789u64}
        ] }))
    }
    /// QGA exec lifecycle (measured on PVE 9.2): exec-start returns a pid;
    /// exec-status answers `{"exited": 0}` (NUMBER, not bool) while running,
    /// `{"exited": 1, "exitcode": 0, "out-data": "..."}` once done. The
    /// result is CONSUMED BY FIRST READ — later polls answer "PID ... does
    /// not exist" as a 5xx with that text in the body.
    async fn agent_exec_start(
        State(st): State<Arc<std::sync::Mutex<MockState>>>,
    ) -> axum::Json<Value> {
        let mut st = st.lock().unwrap();
        st.next_exec_pid += 1;
        axum::Json(json!({ "data": { "pid": st.next_exec_pid } }))
    }
    async fn agent_exec_status(
        State(st): State<Arc<std::sync::Mutex<MockState>>>,
        axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
    ) -> Result<axum::Json<Value>, (StatusCode, axum::Json<Value>)> {
        let pid = q
            .get("pid")
            .and_then(|p| p.parse::<u64>().ok())
            .unwrap_or(0);
        let mut st = st.lock().unwrap();
        if pid == 0 {
            // Replay the real-cluster sample verbatim (the fixture IS the
            // full response, `_contract` annotation included — extra keys
            // pass through the envelope harmlessly): running exec, numeric
            // exited=0.
            return Ok(axum::Json(
                serde_json::from_str::<Value>(test_support::AGENT_EXEC_STATUS_RUNNING)
                    .expect("fixture parses"),
            ));
        }
        // Simulate a fast exec: the FIRST poll already sees the finished
        // result; from the SECOND poll the record is gone (consumed by the
        // first read, exactly like real QGA).
        let polls = st
            .exec_polls
            .entry(pid)
            .and_modify(|n| *n += 1)
            .or_insert(1);
        if *polls == 1 {
            // Replay the real-cluster sample verbatim: finished exec,
            // numeric exited=1, PLAIN-TEXT out-data.
            Ok(axum::Json(
                serde_json::from_str::<Value>(test_support::AGENT_EXEC_STATUS_FINISHED)
                    .expect("fixture parses"),
            ))
        } else {
            Err((
                StatusCode::BAD_GATEWAY,
                axum::Json(json!({"errors": {"pid": "Agent error: PID does not exist"}})),
            ))
        }
    }

    axum::Router::new()
        .route("/api2/json/version", get(version))
        .route("/api2/json/nodes", get(nodes_list))
        .route("/api2/json/cluster/resources", get(resources))
        // Storage faces default to EMPTY (the test asserts the empty-list
        // hint path; PVE answers 200 + [] here, never 404).
        .route(
            "/api2/json/storage",
            get(|| async { axum::Json(json!({ "data": [] })) }),
        )
        .route(
            "/api2/json/nodes/{node}/storage",
            get(|| async { axum::Json(json!({ "data": [] })) }),
        )
        .route(
            "/api2/json/nodes/{node}/{ty}/{vmid}/status/current",
            get(guest_current),
        )
        .route(
            "/api2/json/nodes/{node}/{ty}/{vmid}/config",
            get(guest_config),
        )
        .route("/api2/json/nodes/{node}/{ty}/{vmid}/rrddata", get(rrddata))
        .route(
            "/api2/json/nodes/{node}/{ty}/{vmid}/agent/get-osinfo",
            get(agent_osinfo),
        )
        .route(
            "/api2/json/nodes/{node}/{ty}/{vmid}/agent/exec",
            axum::routing::post(agent_exec_start),
        )
        .route(
            "/api2/json/nodes/{node}/{ty}/{vmid}/agent/exec-status",
            get(agent_exec_status),
        )
        .route("/api2/json/cluster/nextid", get(nextid))
        .route(
            "/api2/json/nodes/{node}/{ty}/{vmid}/snapshot",
            get(snapshots).post(write_with_body),
        )
        .route(
            "/api2/json/nodes/{node}/{ty}/{vmid}/snapshot/{name}",
            axum::routing::delete(write_no_body),
        )
        .route(
            "/api2/json/nodes/{node}/{ty}/{vmid}/snapshot/{name}/rollback",
            axum::routing::post(write_no_body),
        )
        .route(
            "/api2/json/nodes/{node}/{ty}/{vmid}/firewall/rules",
            get(firewall_rules).post(write_with_body),
        )
        .route(
            "/api2/json/nodes/{node}/{ty}/{vmid}/firewall/rules/{pos}",
            axum::routing::delete(write_no_body),
        )
        .route(
            "/api2/json/nodes/{node}/{ty}/{vmid}",
            axum::routing::delete(write_no_body),
        )
        .route(
            "/api2/json/nodes/{node}/{ty}/{vmid}/status/start",
            axum::routing::post(write_with_body),
        )
        .route(
            "/api2/json/nodes/{node}/{ty}/{vmid}/status/stop",
            axum::routing::post(forbidden_write),
        )
        .route(
            "/api2/json/nodes/{node}/vzdump",
            axum::routing::post(write_with_body),
        )
        .route(
            "/api2/json/nodes/{node}/storage/{store}/content",
            get(backup_content),
        )
        .route(
            "/api2/json/nodes/{node}/tasks/{upid}/status",
            get(task_status_ok),
        )
        .route(
            "/api2/json/nodes/{node}/tasks/{upid}/log",
            get(task_log_empty),
        )
        .with_state(state)
}

fn spawn_mock_pve() -> Result<MockPve> {
    // rustls 0.23 needs a CryptoProvider selected when multiple feature
    // sets are in play; ring is what the workspace pins.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let state = Arc::new(std::sync::Mutex::new(MockState {
        guests: json!([
            {"vmid": 102, "name": "win-target-01", "type": "qemu", "status": "running", "node": "lan-pve", "maxmem": 4294967296u64, "maxdisk": 85899345920u64, "maxcpu": 2.0, "template": 0},
            {"vmid": 140, "name": "dmz1-bridge", "type": "lxc", "status": "running", "node": "lan-pve", "maxmem": 536870912u64, "maxdisk": 4294967296u64, "maxcpu": 2.0, "template": 0}
        ]),
        current_status: json!({"status": "running", "uptime": 1000}),
        config: json!({"cores": "2", "memory": "4096", "name": "win-target-01"}),
        version: json!({"version": "9.2.21", "release": "9.2"}),
        rrddata: json!([{"cpu": 0.1, "time": 1}, {"cpu": 0.2, "time": 2}]),
        agent_osinfo: json!({"name": "Microsoft Windows"}),
        nextid: json!("103"),
        snapshot_list: json!([
            {"name": "current"},
            {"name": "pre-clone", "description": "test", "snaptime": 1700000000i64, "vmstate": null},
        ]),
        writes: Vec::new(),
        next_exec_pid: 0,
        exec_polls: std::collections::HashMap::new(),
        backup_content_empty: false,
    }));
    let (tx, rx) = mpsc::channel();
    let state_in_thread = Arc::clone(&state);
    let handle = std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            // The product client is https-only; the mock must speak TLS.
            // Self-signed cert + accept-all client trust are both fine:
            // the daemon config runs verify_ssl = false.
            let cert = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()])
                .context("mock cert")?;
            let tls_cfg = rustls::ServerConfig::builder()
                .with_no_client_auth()
                .with_single_cert(
                    vec![rustls::pki_types::CertificateDer::from(
                        cert.cert.der().to_vec(),
                    )],
                    rustls::pki_types::PrivateKeyDer::try_from(cert.key_pair.serialize_der())
                        .map_err(|e| anyhow::anyhow!("mock key: {e}"))?,
                )
                .context("mock tls config")?;
            let tls = tokio_rustls::TlsAcceptor::from(std::sync::Arc::new(tls_cfg));
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .context("mock bind")?;
            let addr = listener.local_addr().context("mock local addr")?;
            tx.send(addr).unwrap();
            let state = state_in_thread;
            loop {
                let (socket, _) = listener.accept().await?;
                let tls = tls.clone();
                let router = mock_router(state.clone());
                tokio::spawn(async move {
                    let Ok(stream) = tls.accept(socket).await else {
                        return;
                    };
                    // Per-connection HTTP/1.1 over TLS via hyper-util's
                    // auto Builder (axum::serve wants the Listener trait,
                    // which a TlsStream does not satisfy).
                    use hyper_util::rt::{TokioExecutor, TokioIo};
                    let executor = TokioExecutor::new();
                    let hyper_svc = hyper_util::service::TowerToHyperService::new(router);
                    let builder = hyper_util::server::conn::auto::Builder::new(&executor);
                    let conn = builder.serve_connection(TokioIo::new(stream), hyper_svc);
                    let _ = std::pin::pin!(conn).await;
                });
            }
            #[allow(unreachable_code)]
            {
                Ok::<(), anyhow::Error>(())
            }
        })
        .unwrap();
    });
    let addr = rx
        .recv_timeout(Duration::from_secs(5))
        .context("mock server did not bind in time")?;
    Ok(MockPve {
        addr,
        state,
        _handle: handle,
    })
}

/// The running mock PVE: address to point the daemon at, plus the shared
/// state handle tests read write-recorder assertions from.
struct MockPve {
    addr: SocketAddr,
    state: Arc<std::sync::Mutex<MockState>>,
    _handle: std::thread::JoinHandle<()>,
}

impl MockPve {
    fn recorded_writes(&self) -> Vec<(String, String)> {
        self.state.lock().unwrap().writes.clone()
    }
}

const TEST_CONFIG_BASE: &str = r#"
[pve]
host = "127.0.0.1"
port = {PORT}
verify_ssl = false
token_id = "pvebot-ro@pve!mcp"
token_value = "mock-secret"

[security]
protected_vmids = "140-141"
"#;

struct MockEnv {
    _dir: tempfile::TempDir,
    port_dir: PathBuf,
    config_path: PathBuf,
}

fn setup_env(mock_port: u16) -> Result<MockEnv> {
    let dir = tempfile::tempdir()?;
    let port_dir = dir.path().join("portdir");
    std::fs::create_dir_all(&port_dir)?;
    let config_path = dir.path().join("pve-mcp.toml");
    let config = TEST_CONFIG_BASE.replace("{PORT}", &mock_port.to_string());
    std::fs::write(&config_path, config)?;
    Ok(MockEnv {
        _dir: dir,
        port_dir,
        config_path,
    })
}

fn spawn_daemon(env: &MockEnv) -> Result<std::process::Child> {
    let exe = env!("CARGO_BIN_EXE_pve-mcp");
    std::process::Command::new(exe)
        .arg("--config")
        .arg(&env.config_path)
        .arg("--port-dir")
        .arg(&env.port_dir)
        .arg("daemon")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .context("spawning daemon against mock")
}

fn wait_ready(env: &MockEnv, timeout: Duration) -> Result<u16> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if std::time::Instant::now() > deadline {
            anyhow::bail!("daemon did not become ready in time");
        }
        let port_file = env.port_dir.join("admin.port");
        if let Ok(text) = std::fs::read_to_string(&port_file) {
            if let Ok(port) = text.trim().parse::<u16>() {
                if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
                    return Ok(port);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn admin(port: u16, method: &str, params: Value) -> Result<Value> {
    use std::io::{BufRead, BufReader, Write};
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    let request = json!({"id": 1, "method": method, "params": params});
    writeln!(stream, "{request}")?;
    stream.flush()?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    anyhow::ensure!(!line.is_empty(), "no reply");
    Ok(serde_json::from_str(line.trim())?)
}

fn stop_daemon(port: u16) {
    let _ = admin(port, "stop", json!({}));
    std::thread::sleep(Duration::from_millis(300));
}

#[test]
fn cluster_status_arm_returns_version_and_counts() -> Result<()> {
    let mock = spawn_mock_pve()?;
    let env = setup_env(mock.addr.port())?;
    let mut child = spawn_daemon(&env)?;
    let port = match wait_ready(&env, Duration::from_secs(15)) {
        Ok(p) => p,
        Err(e) => {
            if let Ok(dead) = child.wait() {
                let mut err = String::new();
                use std::io::Read;
                if let Some(mut se) = child.stderr.take() {
                    let _ = se.read_to_string(&mut err);
                }
                anyhow::bail!("daemon died: {e}; exit={dead:?}; stderr={err}");
            }
            return Err(e);
        }
    };

    let reply = admin(port, "cluster_status", json!({}))?;
    let result = &reply["result"];
    assert_eq!(result["pve_version"], "9.2.21");
    assert_eq!(result["guests"]["total"], 2);
    assert_eq!(result["guests"]["lxc"], 1);

    stop_daemon(port);
    let _ = child.kill();
    Ok(())
}

#[test]
fn vm_list_arm_filters_by_type() -> Result<()> {
    let mock = spawn_mock_pve()?;
    let env = setup_env(mock.addr.port())?;
    let mut child = spawn_daemon(&env)?;
    let port = wait_ready(&env, Duration::from_secs(15))?;

    let reply = admin(port, "vm_list", json!({"ty": "lxc"}))?;
    let result = &reply["result"];
    assert_eq!(result["count"], 1);
    assert_eq!(result["guests"][0]["vmid"], 140);
    // A non-empty result carries no hint.
    assert!(result.get("hint").is_none());

    stop_daemon(port);
    let _ = child.kill();
    Ok(())
}

#[test]
fn vm_list_empty_result_carries_acl_hint() -> Result<()> {
    let mock = spawn_mock_pve()?;
    let env = setup_env(mock.addr.port())?;
    let mut child = spawn_daemon(&env)?;
    let port = wait_ready(&env, Duration::from_secs(15))?;

    // The silent-empty ACL incident: a too-narrow token scope gets HTTP 200
    // with an empty list. The reply must name the pit instead of looking
    // like a genuinely empty cluster.
    mock.state.lock().unwrap().guests = json!([]);
    let reply = admin(port, "vm_list", json!({}))?;
    let result = &reply["result"];
    assert_eq!(result["count"], 0);
    let hint = result["hint"].as_str().unwrap_or_default();
    assert!(
        hint.contains("PVEAuditor") && hint.contains("/ root"),
        "empty vm_list must carry the ACL hint: {hint}"
    );

    stop_daemon(port);
    let _ = child.kill();
    Ok(())
}

#[test]
fn storage_list_empty_result_carries_acl_hint() -> Result<()> {
    let mock = spawn_mock_pve()?;
    let env = setup_env(mock.addr.port())?;
    let mut child = spawn_daemon(&env)?;
    let port = wait_ready(&env, Duration::from_secs(15))?;

    // Same family as vm_list's silent-empty: PVEAuditor outside the storage
    // paths answers 200 with an empty list. The remote-mode acceptance run
    // surfaced it (storage_list looked like "no storages").
    let reply = admin(port, "storage_list", json!({}))?;
    let result = &reply["result"];
    assert_eq!(result["count"], 0, "mock defines no storages");
    let hint = result["hint"].as_str().unwrap_or_default();
    assert!(
        hint.contains("PVEAuditor"),
        "empty storage_list must carry the ACL hint: {hint}"
    );

    stop_daemon(port);
    let _ = child.kill();
    Ok(())
}

#[test]
fn vm_status_arm_merges_current_and_config() -> Result<()> {
    let mock = spawn_mock_pve()?;
    let env = setup_env(mock.addr.port())?;
    let mut child = spawn_daemon(&env)?;
    let port = wait_ready(&env, Duration::from_secs(15))?;

    let reply = admin(port, "vm_status", json!({"vmid": 102}))?;
    let result = &reply["result"];
    assert_eq!(result["node"], "lan-pve");
    assert_eq!(result["current"]["status"], "running");
    assert_eq!(result["config"]["cores"], "2");

    stop_daemon(port);
    let _ = child.kill();
    Ok(())
}

#[test]
fn vm_metrics_arm_downsamples_rrddata() -> Result<()> {
    let mock = spawn_mock_pve()?;
    let env = setup_env(mock.addr.port())?;
    let mut child = spawn_daemon(&env)?;
    let port = wait_ready(&env, Duration::from_secs(15))?;

    let reply = admin(
        port,
        "vm_metrics",
        json!({"vmid": 102, "timeframe": "hour"}),
    )?;
    let result = &reply["result"];
    assert_eq!(result["points"], 2);
    assert_eq!(result["data"][0]["cpu"], 0.1);

    let bad = admin(
        port,
        "vm_metrics",
        json!({"vmid": 102, "timeframe": "decade"}),
    )?;
    assert!(bad["error"].as_str().unwrap().contains("hour|day"));

    stop_daemon(port);
    let _ = child.kill();
    Ok(())
}

#[test]
fn vm_agent_arm_qemu_only() -> Result<()> {
    let mock = spawn_mock_pve()?;
    let env = setup_env(mock.addr.port())?;
    let mut child = spawn_daemon(&env)?;
    let port = wait_ready(&env, Duration::from_secs(15))?;

    let reply = admin(port, "vm_agent", json!({"vmid": 102, "what": "osinfo"}))?;
    assert_eq!(reply["result"]["osinfo"]["name"], "Microsoft Windows");

    let lxc = admin(port, "vm_agent", json!({"vmid": 140, "what": "ping"}))?;
    assert!(lxc["error"].as_str().unwrap().contains("qemu-only"));

    stop_daemon(port);
    let _ = child.kill();
    Ok(())
}

#[test]
fn snapshot_manage_list_filters_current() -> Result<()> {
    let mock = spawn_mock_pve()?;
    let env = setup_env(mock.addr.port())?;
    let mut child = spawn_daemon(&env)?;
    let port = wait_ready(&env, Duration::from_secs(15))?;

    let reply = admin(
        port,
        "snapshot_manage",
        json!({"vmid": 102, "action": "list"}),
    )?;
    let result = &reply["result"];
    assert_eq!(result["count"], 1); // "current" filtered
    assert_eq!(result["snapshots"][0]["name"], "pre-clone");
    assert!(
        result.get("hint").is_none(),
        "non-empty snapshot list carries no hint"
    );

    // Empty snapshot list answers with the soft hint (fresh guest is normal,
    // but a token without VM.Audit also answers empty).
    mock.state.lock().unwrap().snapshot_list = json!([{ "name": "current" }]);
    let empty = admin(
        port,
        "snapshot_manage",
        json!({"vmid": 102, "action": "list"}),
    )?;
    let empty_res = &empty["result"];
    assert_eq!(empty_res["count"], 0);
    assert!(
        empty_res["hint"]
            .as_str()
            .unwrap_or_default()
            .contains("VM.Audit"),
        "empty snapshot list must carry the soft hint: {}",
        empty_res["hint"]
    );

    stop_daemon(port);
    let _ = child.kill();
    Ok(())
}

#[test]
fn protected_vmid_blocks_power_before_any_api_write() -> Result<()> {
    let mock = spawn_mock_pve()?;
    let env = setup_env(mock.addr.port())?;
    let mut child = spawn_daemon(&env)?;
    let port = wait_ready(&env, Duration::from_secs(15))?;

    let reply = admin(
        port,
        "vm_power",
        json!({"vmid": 140, "action": "shutdown", "confirm": true}),
    )?;
    assert!(
        reply["error"].as_str().unwrap().contains("protected"),
        "guard must refuse: {}",
        reply["error"]
    );

    stop_daemon(port);
    let _ = child.kill();
    Ok(())
}

#[test]
fn read_only_tier_disables_write_arms() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let port_dir = dir.path().join("portdir");
    std::fs::create_dir_all(&port_dir)?;
    let mock = spawn_mock_pve()?;
    let config_path = dir.path().join("pve-mcp.toml");
    // Single [security] section: extend the base (double section = TOML
    // parse error, daemon dies at load, wait_ready times out).
    std::fs::write(
        &config_path,
        format!(
            "{}\naccess_tier = \"read_only\"\n",
            TEST_CONFIG_BASE
                .replace("{PORT}", &mock.addr.port().to_string())
                .trim_end()
        ),
    )?;
    let env = MockEnv {
        _dir: dir,
        port_dir,
        config_path,
    };
    let mut child = spawn_daemon(&env)?;
    let port = wait_ready(&env, Duration::from_secs(15))?;

    let reply = admin(
        port,
        "vm_power",
        json!({"vmid": 102, "action": "start", "confirm": true}),
    )?;
    assert!(
        reply["error"].as_str().unwrap().contains("read_only"),
        "tier must gate writes: {}",
        reply["error"]
    );

    stop_daemon(port);
    let _ = child.kill();
    Ok(())
}

#[test]
fn vm_power_arm_runs_start_and_waits_task() -> Result<()> {
    let mock = spawn_mock_pve()?;
    let env = setup_env(mock.addr.port())?;
    let mut child = spawn_daemon(&env)?;
    let port = wait_ready(&env, Duration::from_secs(15))?;

    // start is not a gated action; the current status is already "running",
    // so first prove the idempotence skip.
    let skip = admin(port, "vm_power", json!({"vmid": 102, "action": "start"}))?;
    let skip_res = &skip["result"];
    assert_eq!(skip_res["skipped"], true);
    assert_eq!(skip_res["reason"], "already running");
    assert!(
        mock.recorded_writes().is_empty(),
        "idempotent skip must send no write: {:?}",
        mock.recorded_writes()
    );

    // A stopped guest reaches the write path; the mock records it and the
    // arm must wait on the task and surface ok=true.
    mock.state.lock().unwrap().current_status = json!({"status": "stopped", "uptime": 0});
    let reply = admin(port, "vm_power", json!({"vmid": 102, "action": "start"}))?;
    let result = &reply["result"];
    assert_eq!(result["ok"], true);
    assert_eq!(result["exitstatus"], "OK");
    assert_eq!(result["vmid"], 102);
    let writes = mock.recorded_writes();
    assert!(
        writes
            .iter()
            .any(|(k, _)| k == "POST /api2/json/nodes/lan-pve/qemu/102/status/start"),
        "start must hit the start endpoint: {:?}",
        writes
    );

    stop_daemon(port);
    let _ = child.kill();
    Ok(())
}

#[test]
fn vm_power_arm_confirm_gate_blocks_gated_action() -> Result<()> {
    let mock = spawn_mock_pve()?;
    let env = setup_env(mock.addr.port())?;
    let mut child = spawn_daemon(&env)?;
    let port = wait_ready(&env, Duration::from_secs(15))?;

    let reply = admin(port, "vm_power", json!({"vmid": 102, "action": "shutdown"}))?;
    assert!(
        reply["error"].as_str().unwrap().contains("confirm"),
        "shutdown without confirm must be gated: {}",
        reply["error"]
    );
    assert!(
        mock.recorded_writes().is_empty(),
        "gated refusal must send no write: {:?}",
        mock.recorded_writes()
    );

    stop_daemon(port);
    let _ = child.kill();
    Ok(())
}

#[test]
fn vm_power_arm_surfaces_api_403_as_error() -> Result<()> {
    let mock = spawn_mock_pve()?;
    let env = setup_env(mock.addr.port())?;
    let mut child = spawn_daemon(&env)?;
    let port = wait_ready(&env, Duration::from_secs(15))?;

    // stop maps to the mock 403 endpoint: the API error must surface as an
    // actionable error string (not silently swallowed).
    let reply = admin(
        port,
        "vm_power",
        json!({"vmid": 102, "action": "stop", "confirm": true}),
    )?;
    assert!(
        reply["error"].as_str().unwrap().contains("forbidden"),
        "403 must surface as actionable error: {}",
        reply["error"]
    );

    stop_daemon(port);
    let _ = child.kill();
    Ok(())
}

#[test]
fn snapshot_manage_create_dry_run_then_execute() -> Result<()> {
    let mock = spawn_mock_pve()?;
    let env = setup_env(mock.addr.port())?;
    let mut child = spawn_daemon(&env)?;
    let port = wait_ready(&env, Duration::from_secs(15))?;

    let dry = admin(
        port,
        "snapshot_manage",
        json!({"vmid": 102, "action": "create", "name": "pre-upgrade"}),
    )?;
    let dry_res = &dry["result"];
    assert_eq!(dry_res["dry_run"], true);
    assert_eq!(dry_res["plan"]["name"], "pre-upgrade");
    assert!(
        mock.recorded_writes().is_empty(),
        "dry-run must send no write: {:?}",
        mock.recorded_writes()
    );

    let reply = admin(
        port,
        "snapshot_manage",
        json!({"vmid": 102, "action": "create", "name": "pre-upgrade", "confirm": true}),
    )?;
    let result = &reply["result"];
    assert_eq!(result["action"], "create");
    assert_eq!(result["upid"], UPID_OK);
    let writes = mock.recorded_writes();
    assert!(
        writes.iter().any(
            |(k, v)| k == "POST /api2/json/nodes/lan-pve/qemu/102/snapshot"
                && v.contains("snapname=pre-upgrade")
        ),
        "create must post the snapname: {:?}",
        writes
    );

    stop_daemon(port);
    let _ = child.kill();
    Ok(())
}

#[test]
fn snapshot_manage_rollback_and_delete_hit_named_endpoints() -> Result<()> {
    let mock = spawn_mock_pve()?;
    let env = setup_env(mock.addr.port())?;
    let mut child = spawn_daemon(&env)?;
    let port = wait_ready(&env, Duration::from_secs(15))?;

    let rb = admin(
        port,
        "snapshot_manage",
        json!({"vmid": 102, "action": "rollback", "name": "pre-clone", "confirm": true}),
    )?;
    assert_eq!(rb["result"]["action"], "rollback");
    assert_eq!(rb["result"]["ok"], true);

    let del = admin(
        port,
        "snapshot_manage",
        json!({"vmid": 102, "action": "delete", "name": "pre-clone", "confirm": true}),
    )?;
    assert_eq!(del["result"]["action"], "delete");

    let writes = mock.recorded_writes();
    assert!(
        writes
            .iter()
            .any(|(k, _)| k
                == "POST /api2/json/nodes/lan-pve/qemu/102/snapshot/pre-clone/rollback"),
        "rollback endpoint: {:?}",
        writes
    );
    assert!(
        writes
            .iter()
            .any(|(k, _)| k == "DELETE /api2/json/nodes/lan-pve/qemu/102/snapshot/pre-clone"),
        "delete endpoint: {:?}",
        writes
    );

    stop_daemon(port);
    let _ = child.kill();
    Ok(())
}

#[test]
fn snapshot_manage_rejects_dot_segment_names() -> Result<()> {
    let mock = spawn_mock_pve()?;
    let env = setup_env(mock.addr.port())?;
    let mut child = spawn_daemon(&env)?;
    let port = wait_ready(&env, Duration::from_secs(15))?;

    // The dot-segment injection wall (review 0003 blocker): a crafted name
    // must be refused at the type boundary before any URL is built.
    for bad in ["..", "../x", "a/b"] {
        let reply = admin(
            port,
            "snapshot_manage",
            json!({"vmid": 102, "action": "delete", "name": bad, "confirm": true}),
        )?;
        assert!(
            reply["error"].as_str().is_some(),
            "name {bad:?} must be refused"
        );
    }
    assert!(
        mock.recorded_writes().is_empty(),
        "injection names must never reach the API: {:?}",
        mock.recorded_writes()
    );

    stop_daemon(port);
    let _ = child.kill();
    Ok(())
}

#[test]
fn backup_manage_list_and_dry_run() -> Result<()> {
    let mock = spawn_mock_pve()?;
    let env = setup_env(mock.addr.port())?;
    let mut child = spawn_daemon(&env)?;
    let port = wait_ready(&env, Duration::from_secs(15))?;

    let list = admin(port, "backup_manage", json!({"action": "list"}))?;
    let list_res = &list["result"];
    assert_eq!(list_res["count"], 1);
    assert!(
        list_res["backups"][0]["volid"]
            .as_str()
            .unwrap()
            .contains("vzdump"),
        "backup rows must surface: {}",
        list_res["backups"][0]
    );

    // Empty backup content answers 200+[] under a narrow token — the hint
    // must name the ACL possibility (200-with-empty family).
    mock.state.lock().unwrap().backup_content_empty = true;
    let empty = admin(port, "backup_manage", json!({"action": "list"}))?;
    let empty_res = &empty["result"];
    assert_eq!(empty_res["count"], 0);
    assert!(
        empty_res["hint"]
            .as_str()
            .unwrap_or_default()
            .contains("Datastore.Audit"),
        "empty backup list must carry the ACL hint: {}",
        empty_res["hint"]
    );
    mock.state.lock().unwrap().backup_content_empty = false;

    let dry = admin(port, "backup_manage", json!({"action": "run", "vmid": 102}))?;
    let dry_res = &dry["result"];
    assert_eq!(dry_res["dry_run"], true);
    assert_eq!(dry_res["plan"]["action"], "vzdump");
    assert!(
        mock.recorded_writes()
            .iter()
            .all(|(k, _)| !k.contains("vzdump")),
        "dry-run must not post vzdump: {:?}",
        mock.recorded_writes()
    );

    stop_daemon(port);
    let _ = child.kill();
    Ok(())
}

#[test]
fn firewall_manage_create_dry_run_then_execute() -> Result<()> {
    let mock = spawn_mock_pve()?;
    let env = setup_env(mock.addr.port())?;
    let mut child = spawn_daemon(&env)?;
    let port = wait_ready(&env, Duration::from_secs(15))?;

    let dry = admin(
        port,
        "firewall_manage",
        json!({"vmid": 102, "action": "create", "action_rule": "ACCEPT", "dport": "443", "proto": "tcp"}),
    )?;
    let dry_res = &dry["result"];
    assert_eq!(dry_res["dry_run"], true);
    assert!(
        mock.recorded_writes().is_empty(),
        "dry-run must send no write: {:?}",
        mock.recorded_writes()
    );

    let reply = admin(
        port,
        "firewall_manage",
        json!({"vmid": 102, "action": "create", "action_rule": "ACCEPT", "dport": "443", "proto": "tcp", "confirm": true}),
    )?;
    let result = &reply["result"];
    assert_eq!(result["vmid"], 102);
    let writes = mock.recorded_writes();
    assert!(
        writes.iter().any(
            |(k, v)| k == "POST /api2/json/nodes/lan-pve/qemu/102/firewall/rules"
                && v.contains("action=ACCEPT")
                && v.contains("dport=443")
        ),
        "create must post the mapped action field: {:?}",
        writes
    );

    let missing = admin(
        port,
        "firewall_manage",
        json!({"vmid": 102, "action": "create", "confirm": true}),
    )?;
    assert!(
        missing["error"].as_str().unwrap().contains("action_rule"),
        "missing action_rule must be refused: {}",
        missing["error"]
    );

    stop_daemon(port);
    let _ = child.kill();
    Ok(())
}

#[test]
fn vm_delete_dry_run_then_refuses_running() -> Result<()> {
    let mock = spawn_mock_pve()?;
    let env = setup_env(mock.addr.port())?;
    let mut child = spawn_daemon(&env)?;
    let port = wait_ready(&env, Duration::from_secs(15))?;

    // Dry-run surfaces the plan and the running-guest warning.
    let dry = admin(port, "vm_delete", json!({"vmid": 102}))?;
    let dry_res = &dry["result"];
    assert_eq!(dry_res["dry_run"], true);
    assert!(
        dry_res["plan"]["note"]
            .as_str()
            .unwrap()
            .contains("RUNNING"),
        "dry-run must warn about the running guest: {}",
        dry_res["plan"]["note"]
    );

    // confirm=true on a running guest is still refused: the stopped-state
    // guardrail is not bypassable by confirm.
    let reply = admin(port, "vm_delete", json!({"vmid": 102, "confirm": true}))?;
    assert!(
        reply["error"].as_str().unwrap().contains("running"),
        "delete must refuse running guests even with confirm: {}",
        reply["error"]
    );
    assert!(
        mock.recorded_writes().is_empty(),
        "refused delete must send no write: {:?}",
        mock.recorded_writes()
    );

    stop_daemon(port);
    let _ = child.kill();
    Ok(())
}

#[test]
fn vm_agent_exec_reads_numeric_exited_result() -> Result<()> {
    let mock = spawn_mock_pve()?;
    let env = setup_env(mock.addr.port())?;
    let mut child = spawn_daemon(&env)?;
    let port = wait_ready(&env, Duration::from_secs(15))?;

    // PVE 9.2 measured: exec-status answers "exited": 1 as a NUMBER, and
    // the result is consumed by the first read (later polls 5xx with "PID
    // does not exist"). as_bool() on the number is always false, so the
    // arm consumed its own result blind and reported inconclusive — this
    // test is the regression for that.
    let reply = admin(
        port,
        "vm_agent_exec",
        json!({"vmid": 102, "command": "true", "confirm": true}),
    )?;
    let result = &reply["result"];
    assert!(
        result.get("inconclusive").is_none(),
        "numeric exited=1 must be read as exited (got: {result})"
    );
    assert_eq!(result["exitcode"], 0);
    // out-data passes through verbatim (plain text on the API face).
    assert_eq!(result["out"], "contract-sample\n");

    stop_daemon(port);
    let _ = child.kill();
    Ok(())
}
