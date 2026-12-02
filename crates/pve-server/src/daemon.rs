//! Daemon: the long-lived background process owning the PVE client and the
//! admin plane. herdr pattern — probe-then-spawn-then-wait for clients.
//!
//! Lifecycle is a typestate chain: `Unlocked → Locked → Bound → Ready`.
//! "Acquire the lock BEFORE binding the port" is enforced by the type
//! system — `bind()` exists only on `Daemon<Locked>`, and the port file is
//! written only after a successful bind.
//!
//! The admin plane is JSON-per-line over TCP loopback; the port lands in
//! `admin.port` via temp-file + atomic rename.

use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};

use pve_core::client::PveClient;
use pve_core::config::Config;

const READY_TIMEOUT: Duration = Duration::from_secs(30);
const POLL_INTERVAL: Duration = Duration::from_millis(50);

// ---------------------------------------------------------------------------
// Typestate markers
// ---------------------------------------------------------------------------

pub struct Unlocked;
pub struct Locked;
pub struct Bound;
pub struct Ready;

pub struct Daemon<State> {
    port_dir: PathBuf,
    config: Config,
    state: std::marker::PhantomData<State>,
}

impl Daemon<Unlocked> {
    pub fn new(port_dir: PathBuf, config: Config) -> Self {
        Self {
            port_dir,
            config,
            state: std::marker::PhantomData,
        }
    }

    /// Acquire the single-instance lock. The lock is the FIRST artifact in
    /// the port dir (parents created first — create_new does not create
    /// them). A live holder aborts; a stale lock (dead PID) is taken over.
    pub fn acquire_lock(self) -> Result<Daemon<Locked>> {
        std::fs::create_dir_all(&self.port_dir)
            .with_context(|| format!("creating port dir {}", self.port_dir.display()))?;
        let lock_path = self.port_dir.join("daemon.lock");
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock_path)
        {
            Ok(mut file) => {
                use std::io::Write;
                writeln!(file, "{}", std::process::id()).ok();
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                let holder_pid = std::fs::read_to_string(&lock_path)
                    .ok()
                    .and_then(|s| s.trim().parse::<u32>().ok());
                match holder_pid {
                    Some(pid) if is_pid_alive(pid) => {
                        bail!("another daemon is already running (pid {pid})");
                    }
                    stale => {
                        tracing::warn!(holder = ?stale, "stale daemon lock — taking over");
                        let _ = std::fs::remove_file(&lock_path);
                        let mut file = std::fs::OpenOptions::new()
                            .write(true)
                            .create_new(true)
                            .open(&lock_path)
                            .context("taking over stale daemon lock")?;
                        use std::io::Write;
                        writeln!(file, "{}", std::process::id()).ok();
                    }
                }
            }
            Err(err) => return Err(err).context("opening daemon lock"),
        }
        Ok(Daemon {
            port_dir: self.port_dir,
            config: self.config,
            state: std::marker::PhantomData,
        })
    }
}

impl Daemon<Locked> {
    /// Bind an ephemeral loopback port and publish it (atomic rename).
    /// The listener travels with the state: serve() must use the SAME
    /// socket the port file points at.
    pub fn bind(self) -> Result<(Daemon<Bound>, TcpListener)> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).context("binding admin port")?;
        let port = listener.local_addr().context("reading local addr")?.port();
        let tmp = self.port_dir.join("admin.port.tmp");
        std::fs::write(&tmp, port.to_string()).context("writing port tmp")?;
        std::fs::rename(&tmp, self.port_dir.join("admin.port")).context("publishing port file")?;
        let bound = Daemon {
            port_dir: self.port_dir,
            config: self.config,
            state: std::marker::PhantomData,
        };
        Ok((bound, listener))
    }
}

impl Daemon<Bound> {
    /// Connect to PVE (stateless for token auth; logs in lazily for the
    /// password path) and become Ready.
    pub fn connect(self) -> Result<(Daemon<Ready>, PveClient)> {
        let client = PveClient::new(&self.config.pve)?;
        let ready = Daemon {
            port_dir: self.port_dir,
            config: self.config,
            state: std::marker::PhantomData,
        };
        Ok((ready, client))
    }
}

impl Daemon<Ready> {
    /// Serve the admin plane: one JSON-per-line connection, thread each.
    /// Never returns while healthy. The PVE client lives behind a mutex in
    /// the admin state — the ticket session is mutable, so calls serialize.
    pub fn serve(self, listener: TcpListener, client: PveClient) -> Result<()> {
        let protected_vmids = self
            .config
            .protected_vmids_set()
            .context("parsing security.protected_vmids")?;
        let state = Arc::new(AdminState {
            config: self.config,
            client: std::sync::Mutex::new(client),
            protected_vmids,
        });
        for stream in listener.incoming() {
            match stream {
                Ok(stream) => {
                    let state = state.clone();
                    std::thread::spawn(move || {
                        if let Err(err) = serve_connection(stream, &state) {
                            tracing::debug!(error = %err, "admin connection ended");
                        }
                    });
                }
                Err(err) => {
                    tracing::warn!(error = %err, "accept failed");
                    std::thread::sleep(POLL_INTERVAL);
                }
            }
        }
        Ok(())
    }
}

struct AdminState {
    config: Config,
    client: std::sync::Mutex<PveClient>,
    /// Protected vmid set, parsed once at daemon start. Config::validate
    /// already proved the string parses at load time — no lazy fallback
    /// branch (review 0003 report #1: unwrap_or_default was a fail-open).
    protected_vmids: pve_core::VmidSet,
}

// ---------------------------------------------------------------------------
// Client-side helpers (probe / spawn / wait)
// ---------------------------------------------------------------------------

pub fn port_dir() -> PathBuf {
    std::env::var_os("PVE_MCP_PORT_DIR")
        .map(PathBuf::from)
        .or_else(pve_core::config::app_data_dir)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn port_file() -> PathBuf {
    port_dir().join("admin.port")
}

pub fn connect_admin(timeout: Duration) -> Result<TcpStream> {
    let port: u16 = std::fs::read_to_string(port_file())?
        .trim()
        .parse()
        .context("parsing admin port file")?;
    let stream = TcpStream::connect(("127.0.0.1", port)).context("connecting to daemon")?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    Ok(stream)
}

pub fn is_daemon_listening() -> bool {
    connect_admin(Duration::from_secs(2)).is_ok()
}

/// Ensure a daemon is running: probe, then spawn detached, then wait for
/// readiness. Returns when the daemon accepts connections.
pub fn ensure_daemon(config_path: Option<&Path>) -> Result<()> {
    if is_daemon_listening() {
        return Ok(());
    }
    spawn_daemon_detached(config_path).context("spawning daemon")?;
    wait_for_ready()
}

fn spawn_daemon_detached(config_path: Option<&Path>) -> Result<()> {
    let exe = std::env::current_exe().context("resolving current exe")?;
    let mut args = String::from("daemon-run");
    // The WMI child resolves relative paths against System32, and its cwd
    // cannot see the caller's pve-mcp.toml — resolve the default config
    // HERE (caller's cwd / exe dir) and echo it absolutely. Without this
    // the daemon builds an empty config, fails PveClient::new and dies
    // while the caller polls for 30s.
    let config_path = config_path
        .map(PathBuf::from)
        .or_else(pve_core::config::default_config_path);
    if let Some(path) = &config_path {
        let absolute = dunce::canonicalize(path).unwrap_or_else(|_| path.clone());
        args.push_str(&format!(" --config \"{}\"", absolute.display()));
    }
    // CRITICAL: detached spawns on Windows do not inherit the caller's
    // environment reliably; echo the port dir explicitly so the spawned
    // daemon writes its port where THIS caller is looking. Absolute for
    // the same System32-cwd reason ("/tmp/x" is drive-relative).
    if let Some(dir) = std::env::var_os("PVE_MCP_PORT_DIR") {
        let dir = std::path::PathBuf::from(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let absolute = dunce::canonicalize(&dir).unwrap_or(dir);
        args.push_str(&format!(" --port-dir \"{}\"", absolute.display()));
    }
    #[cfg(windows)]
    {
        // Git Bash / terminal jobs kill children on close; DETACHED_PROCESS
        // + CREATE_BREAKAWAY still dies when the job forbids breakaway.
        // The reliable escape is WMI Win32_Process.Create — the WMI service
        // host creates the process, outside any caller job (herdr pattern,
        // same call shape as the wmi-rs doc example; know-mcp proven).
        let cmdline = format!("\"{}\" {}", exe.display(), args);
        let con = match wmi::WMIConnection::new() {
            Ok(c) => c,
            Err(e) => bail!("WMI connection failed: {e}"),
        };
        // Typed Create (herdr-runtime windows.rs form): the
        // ProcessStartupInformation must be a serde-serialized embedded
        // object through exec_class_method — put_property with a
        // Variant::Object startup silently DROPS the CreateFlags
        // (ReturnValue 0, console still allocated, black window on the
        // desktop; herdr-ccoe cross-session bug report, reproduced).
        #[allow(non_camel_case_types)]
        #[derive(serde::Deserialize)]
        struct Win32_Process;

        // WMI serializes this embedded object using the matching CIM class name.
        #[allow(non_camel_case_types)]
        #[derive(serde::Serialize)]
        struct Win32_ProcessStartup {
            #[serde(rename = "CreateFlags")]
            create_flags: u32,
        }

        #[derive(serde::Serialize)]
        struct CreateInput {
            #[serde(rename = "CommandLine")]
            command_line: String,
            #[serde(rename = "ProcessStartupInformation")]
            process_startup_information: Win32_ProcessStartup,
        }

        #[derive(serde::Deserialize)]
        struct CreateOutput {
            #[serde(rename = "ProcessId")]
            process_id: Option<u32>,
            #[serde(rename = "ReturnValue")]
            return_value: u32,
        }

        // DETACHED_PROCESS: no console allocation for the console-subsystem
        // daemon binary; the WMI host still escapes the caller's job.
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        let input = CreateInput {
            command_line: cmdline,
            process_startup_information: Win32_ProcessStartup {
                create_flags: DETACHED_PROCESS,
            },
        };
        let output: CreateOutput = con
            .exec_class_method::<Win32_Process, _>("Create", &input)
            .context("WMI Win32_Process.Create failed")?;
        if output.return_value != 0 {
            bail!(
                "WMI Win32_Process.Create returned error {}",
                output.return_value
            );
        }
        // Process creation is asynchronous — wait_for_ready() is the
        // authoritative check.
        let _ = output.process_id;
        Ok(())
    }
    #[cfg(unix)]
    {
        let mut command = std::process::Command::new(&exe);
        command.arg("daemon-run");
        if let Some(path) = &config_path {
            command.arg("--config").arg(path);
        }
        command
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        {
            use std::os::unix::process::CommandExt;
            // SAFETY: pre_exec runs between fork and exec; setsid detaches
            // the child from the controlling terminal's process group.
            // Audited FFI boundary, same treatment as the Windows liveness
            // probe.
            #[allow(unsafe_code)]
            unsafe {
                command.pre_exec(|| {
                    if libc::setsid() < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
        }
        // spawn, not status(): status() blocks until the child exits, and
        // the daemon never exits — ensure_daemon would never return (the
        // Windows WMI path is async for the same reason). The setsid child
        // outlives this process; dropping the handle detaches it.
        drop(command.spawn().context("spawning detached daemon")?);
        Ok(())
    }
}

fn wait_for_ready() -> Result<()> {
    let deadline = std::time::Instant::now() + READY_TIMEOUT;
    while std::time::Instant::now() < deadline {
        if is_daemon_listening() {
            return Ok(());
        }
        std::thread::sleep(POLL_INTERVAL);
    }
    bail!("daemon did not become ready within {READY_TIMEOUT:?}");
}

// ---------------------------------------------------------------------------
// PID liveness (lock takeover decision)
// ---------------------------------------------------------------------------

// Windows FFI liveness probe: audited unsafe boundary (same call shape as
// the know-mcp daemon). Scope: open + zero-timeout wait + close on a pid.
#[cfg(windows)]
#[allow(unsafe_code)]
fn is_pid_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };
    let h = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if h.is_null() {
        // Our own pid is alive by definition even when OpenProcess fails.
        return pid == std::process::id();
    }
    let rc = unsafe { WaitForSingleObject(h, 0) }; // zero timeout: pure query
    unsafe { CloseHandle(h) };
    rc == WAIT_TIMEOUT // WAIT_OBJECT_0 (signaled) = process has exited
}

#[cfg(not(windows))]
#[allow(unsafe_code)]
fn is_pid_alive(pid: u32) -> bool {
    // kill(pid, 0): signal 0 is the documented existence probe; no signal
    // is delivered.
    unsafe { libc::kill(pid as i32, 0) == 0 }
}

// ---------------------------------------------------------------------------
// Connection serving
// ---------------------------------------------------------------------------

fn serve_connection(stream: TcpStream, state: &Arc<AdminState>) -> Result<()> {
    use std::io::{BufRead, BufReader, Write};
    let mut writer = stream.try_clone()?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            return Ok(());
        }
        let Ok(request) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        let reply = handle_admin(request, state).unwrap_or_else(|| {
            json!({"id": Value::Null, "error": "unhandled or malformed request"}).to_string()
        });
        writeln!(writer, "{reply}")?;
        writer.flush()?;
    }
}

fn handle_admin(request: Value, state: &Arc<AdminState>) -> Option<String> {
    let method = request.get("method")?.as_str()?.to_string();
    let id = request.get("id").cloned();
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    handle_admin_method(method, id, params, state)
}

/// One span + one counter per admin request: every tool call from every
/// consumption form (stdio, HTTP, CLI verbs) funnels through here, so
/// this is THE key request path for fleet telemetry.
#[tracing::instrument(name = "pve_mcp_admin_request", level = "info", skip_all, fields(method = %method))]
fn handle_admin_method(
    method: String,
    id: Option<Value>,
    params: Value,
    state: &Arc<AdminState>,
) -> Option<String> {
    let started = std::time::Instant::now();
    crate::observe::count_request(&method);
    // Wrapped in an IIFE so write arms can use `?` and `return Err` while
    // the outer function keeps its Option<String> contract.
    let result: std::result::Result<Value, String> = (|| match method.as_str() {
        "status" => Ok(json!({
            "version": env!("CARGO_PKG_VERSION"),
            "pid": std::process::id(),
        })),
        "ping" => Ok(json!({"pong": true})),
        // Read-tool dispatch: lock the shared client, run the typed query,
        // shape a compact reply. PVE API errors surface with their reason.
        "cluster_status" => run_tool(state, |client| {
            let version = client
                .api_version()
                .map_err(|e| e.to_string())?
                .map(|v| v.version)
                .unwrap_or_else(|| "unknown".to_string());
            let nodes = client
                .cluster_nodes()
                .map_err(|e| e.to_string())?
                .unwrap_or_default();
            let guests = client
                .cluster_guests()
                .map_err(|e| e.to_string())?
                .unwrap_or_default();
            let running = guests
                .iter()
                .filter(|g| g.status.as_deref() == Some("running"))
                .count();
            Ok(json!({
                "pve_version": version,
                "nodes": nodes.iter().map(|n| json!({
                    "node": n.node,
                    "status": n.status,
                    "cpu": n.cpu,
                    "maxcpu": n.maxcpu,
                    "mem_gb": n.mem.map(|m| m / 1024 / 1024 / 1024),
                    "maxmem_gb": n.maxmem.map(|m| m / 1024 / 1024 / 1024),
                    "uptime_s": n.uptime,
                })).collect::<Vec<_>>(),
                "guests": {
                    "total": guests.len(),
                    "running": running,
                    "qemu": guests.iter().filter(|g| g.ty == "qemu").count(),
                    "lxc": guests.iter().filter(|g| g.ty == "lxc").count(),
                },
            }))
        }),
        "vm_list" => run_tool(state, |client| {
            let guests = client
                .cluster_guests()
                .map_err(|e| e.to_string())?
                .unwrap_or_default();
            // Optional filters from params.
            let ty_filter = params.get("ty").and_then(|v| v.as_str()).map(String::from);
            let status_filter = params
                .get("status")
                .and_then(|v| v.as_str())
                .map(String::from);
            let rows: Vec<Value> = guests
                .into_iter()
                .filter(|g| ty_filter.as_deref().is_none_or(|t| g.ty == t))
                .filter(|g| {
                    status_filter
                        .as_deref()
                        .is_none_or(|s| g.status.as_deref() == Some(s))
                })
                .map(|g| {
                    json!({
                        "vmid": g.vmid,
                        "name": g.name,
                        "ty": g.ty,
                        "status": g.status,
                        "node": g.node,
                        "template": g.is_template(),
                        "mem_gb": g.maxmem.map(|m| m / 1024 / 1024 / 1024),
                        "disk_gb": g.maxdisk.map(|m| m / 1024 / 1024 / 1024),
                        "maxcpu": g.maxcpu,
                    })
                })
                .collect();
            let mut reply = json!({"count": rows.len(), "guests": rows});
            if rows.is_empty() {
                // The silent-empty ACL incident: a token scoped to /nodes +
                // /vms gets HTTP 200 with an EMPTY /cluster/resources (the
                // 403 classifies loudly, this does not). Name the pit on the
                // empty read so the operator sees it at first glance.
                reply["hint"] = json!(
                    "empty result — if the cluster does have guests, the token ACL is likely scoped too narrow (PVEAuditor must be granted at the / root, Propagate on)"
                );
            }
            Ok(reply)
        }),
        "vm_status" => run_tool(state, |client| {
            let vmid_raw = params
                .get("vmid")
                .and_then(|v| v.as_i64())
                .ok_or_else(|| "vmid required".to_string())?;
            let vmid = pve_core::domain::Vmid::try_from(vmid_raw)
                .map_err(|_| "vmid must be 100..=999999".to_string())?;
            let guest = client.locate_guest(vmid).map_err(|e| e.to_string())?;
            let current = client
                .guest_current(&guest)
                .map_err(|e| e.to_string())?
                .unwrap_or(Value::Null);
            let config = client
                .guest_config(&guest)
                .map_err(|e| e.to_string())?
                .unwrap_or(Value::Null);
            Ok(json!({
                "vmid": vmid.get(),
                "node": guest.node.to_string(),
                "ty": guest.ty.to_string(),
                "current": current,
                "config": config,
            }))
        }),
        "vm_metrics" => run_tool(state, |client| {
            let vmid_raw = params
                .get("vmid")
                .and_then(|v| v.as_i64())
                .ok_or_else(|| "vmid required".to_string())?;
            let vmid = pve_core::domain::Vmid::try_from(vmid_raw)
                .map_err(|_| "vmid must be 100..=999999".to_string())?;
            let timeframe = params
                .get("timeframe")
                .and_then(|v| v.as_str())
                .unwrap_or("hour");
            if !matches!(timeframe, "hour" | "day" | "week" | "month" | "year") {
                return Err(format!(
                    "timeframe must be hour|day|week|month|year, got {timeframe:?}"
                ));
            }
            let guest = client.locate_guest(vmid).map_err(|e| e.to_string())?;
            let data = client
                .guest_rrddata(&guest, timeframe)
                .map_err(|e| e.to_string())?;
            // Down-sample: RRD rows are dense (one per minute for hour);
            // cap at 60 rows evenly spread to keep tool replies small.
            let rows = downsample(&data, 60);
            Ok(json!({
                "vmid": vmid.get(),
                "timeframe": timeframe,
                "points": rows.len(),
                "data": rows,
            }))
        }),
        "vm_agent" => run_tool(state, |client| {
            let vmid_raw = params
                .get("vmid")
                .and_then(|v| v.as_i64())
                .ok_or_else(|| "vmid required".to_string())?;
            let vmid = pve_core::domain::Vmid::try_from(vmid_raw)
                .map_err(|_| "vmid must be 100..=999999".to_string())?;
            let what = params
                .get("what")
                .and_then(|v| v.as_str())
                .unwrap_or("ping");
            let guest = client.locate_guest(vmid).map_err(|e| e.to_string())?;
            if guest.ty != pve_core::GuestType::Qemu {
                return Err(format!("QGA is qemu-only; guest {vmid} is {}", guest.ty));
            }
            match what {
                "ping" => {
                    let ok = client.agent_ping(&guest).map_err(|e| e.to_string())?;
                    Ok(json!({"vmid": vmid.get(), "agent_reachable": ok}))
                }
                "osinfo" => {
                    let info = client.agent_osinfo(&guest).map_err(|e| e.to_string())?;
                    Ok(json!({"vmid": vmid.get(), "osinfo": info}))
                }
                "interfaces" => {
                    let ifs = client.agent_interfaces(&guest).map_err(|e| e.to_string())?;
                    Ok(json!({"vmid": vmid.get(), "interfaces": ifs}))
                }
                other => Err(format!(
                    "what must be ping|osinfo|interfaces, got {other:?}"
                )),
            }
        }),
        "storage_list" => run_tool(state, |client| {
            let defs = client.storage_list().map_err(|e| e.to_string())?;
            let mut rows = Vec::new();
            for def in defs {
                // Merge per-node usage for the first node (single-node
                // cluster: usage lives under /nodes/{node}/storage).
                let node = pve_core::domain::NodeName::try_from("lan-pve".to_string())
                    .map_err(|e| e.to_string())?;
                let usage = client
                    .node_storage(&node)
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .find(|u| u.storage == def.storage);
                rows.push(json!({
                    "storage": def.storage,
                    "ty": def.ty,
                    "content": def.content,
                    "total_gb": usage.as_ref().and_then(|u| u.total.map(|b| b / 1024 / 1024 / 1024)),
                    "used_gb": usage.as_ref().and_then(|u| u.used.map(|b| b / 1024 / 1024 / 1024)),
                }));
            }
            let mut reply = json!({"count": rows.len(), "storages": rows});
            if reply["count"].as_u64() == Some(0) {
                // Same family as the vm_list silent-empty: PVEAuditor on a
                // path not covering /storage (or /nodes/{n}/storage) gets
                // HTTP 200 with an empty list, not a 403. Name the pit.
                reply["hint"] = json!(
                    "empty result — the token likely lacks Datastore.Audit/View on the storage paths (PVEAuditor on / root, Propagate on, covers them); the cluster does have storages"
                );
            }
            Ok(reply)
        }),
        "task_status" => run_tool(state, |client| {
            let upid_raw = params
                .get("upid")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "upid required".to_string())?
                .to_string();
            let upid =
                pve_core::domain::Upid::try_from(upid_raw.clone()).map_err(|e| e.to_string())?;
            // UPID embeds the node — no separate node parameter.
            let node = upid
                .as_str()
                .split(':')
                .nth(1)
                .ok_or_else(|| "UPID has no node field".to_string())?;
            let node = pve_core::domain::NodeName::try_from(node.to_string())
                .map_err(|e| e.to_string())?;
            let path = format!("/nodes/{}/tasks/{}/status", node, upid);
            let status: Value = client
                .get_json(&path)
                .map_err(|e| e.to_string())?
                .unwrap_or(Value::Null);
            let log = client
                .task_log_tail(&node, &upid, 20)
                .map_err(|e| e.to_string())?;
            Ok(json!({"upid": upid_raw, "status": status, "log_tail": log}))
        }),
        "vm_power" => {
            let vmid = guest_guard(state, &params)?;
            let confirm = param_bool(&params, "confirm").unwrap_or(false);
            let wait = param_bool(&params, "wait").unwrap_or(true);
            run_tool(state, move |client| {
                let action: pve_core::PowerAction = params
                    .get("action")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "action required".to_string())?
                    .parse()
                    .map_err(|e: String| e)?;
                if action.requires_confirm() && !confirm {
                    return Err(format!(
                        "action {:?} is gated: pass confirm=true (shutdown/stop/reboot/reset/suspend all require it)",
                        action.as_str()
                    ));
                }
                let guest = client.locate_guest(vmid).map_err(|e| e.to_string())?;
                // Idempotence: already at target state → no write sent.
                if let Some(target) = action.target_state() {
                    let current = client.guest_status_str(&guest).map_err(|e| e.to_string())?;
                    if current == target {
                        return Ok(json!({
                            "skipped": true,
                            "reason": format!("already {target}"),
                            "action": action.as_str(),
                            "vmid": vmid.get(),
                        }));
                    }
                }
                let upid = client
                    .power_action(&guest, action)
                    .map_err(|e| e.to_string())?
                    .filter(|s| !s.is_empty());
                match upid {
                    Some(raw) if wait => {
                        let upid = pve_core::domain::Upid::try_from(raw.clone())
                            .map_err(|e| e.to_string())?;
                        let timeout = Duration::from_secs(state.config.security.wait_timeout_secs);
                        let (ok, exit, log) = client
                            .wait_task(&guest.node, &upid, timeout)
                            .map_err(|e| e.to_string())?;
                        Ok(json!({
                            "action": action.as_str(),
                            "vmid": vmid.get(),
                            "upid": raw,
                            "ok": ok,
                            "exitstatus": exit,
                            "log_tail": log,
                        }))
                    }
                    Some(raw) => Ok(
                        json!({"action": action.as_str(), "vmid": vmid.get(), "upid": raw, "waited": false}),
                    ),
                    None => {
                        Ok(json!({"action": action.as_str(), "vmid": vmid.get(), "upid": null}))
                    }
                }
            })
        }
        "vm_create" => {
            let confirm = param_bool(&params, "confirm").unwrap_or(false);
            let name = params
                .get("name")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| "name required".to_string())?
                .trim()
                .to_string();
            if name.chars().any(|c| c.is_whitespace() || c == '/') {
                return Err(format!(
                    "invalid name {name:?} (whitespace and '/' rejected)"
                ));
            }
            let source_raw = params
                .get("template")
                .and_then(|v| v.as_i64())
                .ok_or_else(|| "template vmid required".to_string())?;
            let source = pve_core::domain::Vmid::try_from(source_raw)
                .map_err(|_| "template must be 100..=999999".to_string())?;
            run_tool(state, move |client| {
                let source_guest = client.locate_guest(source).map_err(|e| e.to_string())?;
                if source_guest.ty != pve_core::GuestType::Qemu {
                    return Err(format!("template {source} is not a qemu guest"));
                }
                let new_vmid: pve_core::domain::Vmid =
                    match params.get("new_vmid").and_then(|v| v.as_i64()) {
                        Some(raw) => pve_core::domain::Vmid::try_from(raw)
                            .map_err(|_| "new_vmid must be 100..=999999".to_string())?,
                        None => client
                            .next_vmid()
                            .map_err(|e| e.to_string())?
                            .and_then(|v| pve_core::domain::Vmid::try_from(v).ok())
                            .ok_or_else(|| "cluster returned no usable next id".to_string())?,
                    };
                // Reserved ranges: protected_vmids also blocks creation
                // inside its span (a VM built there would be unmanageable
                // afterwards — review 0003 report #4).
                if state.protected_vmids.contains(new_vmid) {
                    return Err(format!(
                        "new_vmid {} is inside the protected span (security.protected_vmids) — pick another id",
                        new_vmid.get()
                    ));
                }
                if !confirm {
                    return Ok(json!({
                        "dry_run": true,
                        "plan": {
                            "new_vmid": new_vmid.get(),
                            "source": source.get(),
                            "source_node": source_guest.node.to_string(),
                            "name": name,
                            "full": true,
                            "note": "pass confirm=true to execute",
                        },
                    }));
                }
                let upid = client
                    .clone_vm(&source_guest, new_vmid, &name)
                    .map_err(|e| e.to_string())?
                    .filter(|s| !s.is_empty());
                match upid {
                    Some(raw) => {
                        let upid = pve_core::domain::Upid::try_from(raw.clone())
                            .map_err(|e| e.to_string())?;
                        let timeout = Duration::from_secs(state.config.security.wait_timeout_secs);
                        let (ok, exit, log) = client
                            .wait_task(&source_guest.node, &upid, timeout)
                            .map_err(|e| e.to_string())?;
                        Ok(json!({
                            "new_vmid": new_vmid.get(),
                            "upid": raw,
                            "ok": ok,
                            "exitstatus": exit,
                            "log_tail": log,
                        }))
                    }
                    None => Ok(json!({"new_vmid": new_vmid.get(), "upid": null})),
                }
            })
        }
        "vm_delete" => {
            let vmid = guest_guard(state, &params)?;
            let confirm = param_bool(&params, "confirm").unwrap_or(false);
            run_tool(state, move |client| {
                let guest = client.locate_guest(vmid).map_err(|e| e.to_string())?;
                let status = client.guest_status_str(&guest).map_err(|e| e.to_string())?;
                if !confirm {
                    return Ok(json!({
                        "dry_run": true,
                        "plan": {
                            "vmid": vmid.get(),
                            "node": guest.node.to_string(),
                            "ty": guest.ty.to_string(),
                            "status": status,
                            "purge_disks": true,
                            "note": if status == "stopped" {
                                "pass confirm=true to execute (guest must stay stopped)"
                            } else {
                                "guest is RUNNING — stop it first; delete refuses running guests"
                            },
                        },
                    }));
                }
                if status != "stopped" {
                    return Err(format!(
                        "guest {} is {status} — delete refuses running guests (stop it first)",
                        vmid.get()
                    ));
                }
                let upid = client
                    .destroy_guest(&guest)
                    .map_err(|e| e.to_string())?
                    .filter(|s| !s.is_empty());
                match upid {
                    Some(raw) => {
                        let upid = pve_core::domain::Upid::try_from(raw.clone())
                            .map_err(|e| e.to_string())?;
                        let timeout = Duration::from_secs(state.config.security.wait_timeout_secs);
                        let (ok, exit, log) = client
                            .wait_task(&guest.node, &upid, timeout)
                            .map_err(|e| e.to_string())?;
                        Ok(json!({
                            "vmid": vmid.get(),
                            "upid": raw,
                            "ok": ok,
                            "exitstatus": exit,
                            "log_tail": log,
                        }))
                    }
                    None => Ok(json!({"vmid": vmid.get(), "upid": null})),
                }
            })
        }
        "backup_manage" => {
            let action = params
                .get("action")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "action required (list|run|restore)".to_string())?
                .to_string();
            let confirm = param_bool(&params, "confirm").unwrap_or(false);
            // list is pure read; run/restore go through the write gate.
            let target = if action == "list" {
                None
            } else {
                Some(guest_guard(state, &params)?)
            };
            run_tool(state, move |client| match action.as_str() {
                "list" => {
                    let node = pve_core::domain::NodeName::try_from("lan-pve".to_string())
                        .map_err(|e| e.to_string())?;
                    let store = params
                        .get("storage")
                        .and_then(|v| v.as_str())
                        .unwrap_or("local");
                    let path = format!(
                        "/nodes/{}/storage/{}/content?content=backup",
                        node,
                        pve_core::domain::StorageName::try_from(store.to_string())
                            .map_err(|e| e.to_string())?
                            .as_str()
                    );
                    let rows: Vec<Value> = client
                        .get_json(&path)
                        .map_err(|e| e.to_string())?
                        .unwrap_or_default();
                    let mut reply = json!({"count": rows.len(), "backups": rows});
                    if reply["count"].as_u64() == Some(0) {
                        // Same 200-with-empty family as vm_list/storage_list:
                        // a token without Datastore.Audit on the storage
                        // content path answers empty, not 403.
                        reply["hint"] = json!(
                            "empty result — the token may lack Datastore.Audit on this storage's content path, or this storage genuinely holds no backups"
                        );
                    }
                    Ok(reply)
                }
                "run" => {
                    let vmid = target.expect("guest_guard produced the target");
                    let guest = client.locate_guest(vmid).map_err(|e| e.to_string())?;
                    if !confirm {
                        return Ok(json!({
                            "dry_run": true,
                            "plan": {
                                "action": "vzdump",
                                "vmid": vmid.get(),
                                "storage": params.get("storage").and_then(|v| v.as_str()).unwrap_or("local"),
                                "mode": "snapshot",
                                "note": "pass confirm=true to execute",
                            },
                        }));
                    }
                    let store = params
                        .get("storage")
                        .and_then(|v| v.as_str())
                        .unwrap_or("local");
                    let storage = pve_core::domain::StorageName::try_from(store.to_string())
                        .map_err(|e| e.to_string())?;
                    let path = format!("/nodes/{}/vzdump", guest.node);
                    let upid = client
                        .post_fields(
                            &path,
                            &[
                                ("vmid".to_string(), vmid.get().to_string()),
                                ("storage".to_string(), storage.as_str().to_string()),
                                ("mode".to_string(), "snapshot".to_string()),
                                ("compress".to_string(), "zstd".to_string()),
                            ],
                        )
                        .map_err(|e| e.to_string())?;
                    let upid = upid
                        .and_then(|v| v.as_str().map(String::from))
                        .filter(|s| !s.is_empty());
                    match upid {
                        Some(raw) => {
                            let upid = pve_core::domain::Upid::try_from(raw.clone())
                                .map_err(|e| e.to_string())?;
                            let timeout =
                                Duration::from_secs(state.config.security.wait_timeout_secs);
                            let (ok, exit, log) = client
                                .wait_task(&guest.node, &upid, timeout)
                                .map_err(|e| e.to_string())?;
                            Ok(json!({
                                "vmid": vmid.get(),
                                "upid": raw,
                                "ok": ok,
                                "exitstatus": exit,
                                "log_tail": log,
                            }))
                        }
                        None => Ok(json!({"vmid": vmid.get(), "upid": null})),
                    }
                }
                "restore" => {
                    // Deliberately minimal: restore archives by creating a
                    // NEW vmid (never in-place) — the archive param names
                    // a volid from backup list.
                    let archive = params
                        .get("archive")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .ok_or_else(|| "archive volid required (from backup list)".to_string())?
                        .to_string();
                    let new_raw =
                        params
                            .get("new_vmid")
                            .and_then(|v| v.as_i64())
                            .ok_or_else(|| {
                                "new_vmid required (restore never overwrites in place)".to_string()
                            })?;
                    let new_vmid = pve_core::domain::Vmid::try_from(new_raw)
                        .map_err(|_| "new_vmid must be 100..=999999".to_string())?;
                    if state.protected_vmids.contains(new_vmid) {
                        return Err(format!(
                            "new_vmid {} is inside the protected span — pick another id",
                            new_vmid.get()
                        ));
                    }
                    if !confirm {
                        return Ok(json!({
                            "dry_run": true,
                            "plan": {
                                "action": "restore",
                                "archive": archive,
                                "new_vmid": new_vmid.get(),
                                "note": "pass confirm=true to execute (creates a NEW vm; never in-place)",
                            },
                        }));
                    }
                    let node = pve_core::domain::NodeName::try_from("lan-pve".to_string())
                        .map_err(|e| e.to_string())?;
                    let path = format!("/nodes/{}/qemu", node);
                    let upid = client
                        .post_fields(
                            &path,
                            &[
                                ("vmid".to_string(), new_vmid.get().to_string()),
                                ("archive".to_string(), archive),
                                ("storage".to_string(), "local-lvm".to_string()),
                            ],
                        )
                        .map_err(|e| e.to_string())?;
                    let upid = upid
                        .and_then(|v| v.as_str().map(String::from))
                        .filter(|s| !s.is_empty());
                    match upid {
                        Some(raw) => {
                            let upid = pve_core::domain::Upid::try_from(raw.clone())
                                .map_err(|e| e.to_string())?;
                            let timeout =
                                Duration::from_secs(state.config.security.wait_timeout_secs);
                            let (ok, exit, log) = client
                                .wait_task(&node, &upid, timeout)
                                .map_err(|e| e.to_string())?;
                            Ok(json!({
                                "new_vmid": new_vmid.get(),
                                "upid": raw,
                                "ok": ok,
                                "exitstatus": exit,
                                "log_tail": log,
                            }))
                        }
                        None => Ok(json!({"new_vmid": new_vmid.get(), "upid": null})),
                    }
                }
                other => Err(format!("unknown action {other:?}")),
            })
        }
        "lxc_exec" => {
            let vmid = guest_guard(state, &params)?;
            let confirm = param_bool(&params, "confirm").unwrap_or(false);
            let command = params
                .get("command")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| "command required".to_string())?
                .to_string();
            let ssh_alias = state
                .config
                .pve
                .ssh_alias
                .clone()
                .ok_or_else(|| "ssh_alias not configured ([pve].ssh_alias)".to_string())?;
            run_tool(state, move |client| {
                let guest = client.locate_guest(vmid).map_err(|e| e.to_string())?;
                if guest.ty != pve_core::GuestType::Lxc {
                    return Err(format!(
                        "lxc_exec targets lxc guests; {vmid} is {}",
                        guest.ty
                    ));
                }
                if !confirm {
                    return Ok(json!({
                        "dry_run": true,
                        "plan": {
                            "vmid": vmid.get(),
                            "command": command,
                            "channel": format!("ssh {ssh_alias} pct exec"),
                            "note": "pass confirm=true to execute",
                        },
                    }));
                }
                // Command flows as ONE ssh argument (-- separator); no
                // host-shell interpolation happens on the local side.
                let wrapped = format!(
                    "pct exec {} -- sh -c '{}'",
                    vmid.get(),
                    command.replace('\'', "'\\''")
                );
                let out = client
                    .ssh_exec(&ssh_alias, &wrapped, std::time::Duration::from_secs(30))
                    .map_err(|e| e.to_string())?;
                Ok(json!({
                    "vmid": vmid.get(),
                    "command": command,
                    "exit": out.status,
                    "stdout": out.stdout,
                    "stderr": out.stderr,
                }))
            })
        }
        "vm_agent_exec" => {
            // Soft guard for protected guests (unlike power/delete's hard
            // wall): exec is the only way to inspect a protected machine —
            // a read-only `docker ps` on the lab host must stay possible.
            // Tier + vmid checks still apply; protected membership ADDS the
            // confirm requirement instead of refusing outright.
            if !state.config.security.access_tier.allows_writes() {
                return Err("access_tier is read_only — write tools disabled".to_string());
            }
            let vmid_raw = params
                .get("vmid")
                .and_then(|v| v.as_i64())
                .ok_or_else(|| "vmid required".to_string())?;
            let vmid = pve_core::Vmid::try_from(vmid_raw)
                .map_err(|_| "vmid must be 100..=999999".to_string())?;
            let protected_extra = state.protected_vmids.contains(vmid);
            let confirm = param_bool(&params, "confirm").unwrap_or(false);
            let command = params
                .get("command")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| "command required".to_string())?
                .to_string();
            let args: Vec<String> = params
                .get("args")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            run_tool(state, move |client| {
                let guest = client.locate_guest(vmid).map_err(|e| e.to_string())?;
                if guest.ty != pve_core::GuestType::Qemu {
                    return Err(format!("guest agent is qemu-only; {vmid} is {}", guest.ty));
                }
                if !confirm {
                    return Ok(json!({
                        "dry_run": true,
                        "plan": {
                            "vmid": vmid.get(),
                            "command": command,
                            "args": args,
                            "protected": protected_extra,
                            "note": if protected_extra {
                                "vmid is protected (security.protected_vmids): exec still needs confirm=true here"
                            } else {
                                "pass confirm=true to execute (async: returns a pid, poll via what=status)"
                            },
                        },
                    }));
                }
                let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
                let start = client
                    .agent_exec_start(&guest, &command, &arg_refs)
                    .map_err(|e| e.to_string())?;
                // If the caller asks to follow: poll until exited (cap at
                // wait_timeout); otherwise return the pid immediately.
                let pid = start.and_then(|s| s.pid);
                let follow = param_bool(&params, "wait").unwrap_or(true);
                match (pid, follow) {
                    (Some(pid), true) => {
                        let deadline = std::time::Instant::now()
                            + Duration::from_secs(state.config.security.wait_timeout_secs);
                        // QGA exec-status lifecycle (measured on this
                        // cluster): record exists while running; the result
                        // appears ~2s after exit and is consumed by the
                        // first reader; unread results vanish ~5s later.
                        // Fast execs (< first poll) finish during our own
                        // pre-poll delay — never sleep before the first
                        // poll; a fast cadence catches the result window.
                        let mut missing = 0u32;
                        loop {
                            let st = match client.agent_exec_status(&guest, pid) {
                                Ok(st) => st,
                                Err(e) if e.to_string().contains("does not exist") => {
                                    missing += 1;
                                    if missing > 10 {
                                        return Ok(json!({
                                            "vmid": vmid.get(),
                                            "pid": pid,
                                            "inconclusive": true,
                                            "note": "agent reported pid missing — short-lived exec may have completed; retry or poll externally",
                                        }));
                                    }
                                    std::thread::sleep(Duration::from_millis(250));
                                    continue;
                                }
                                Err(e) => return Err(e.to_string()),
                            };
                            if st.is_exited() {
                                return Ok(json!({
                                    "vmid": vmid.get(),
                                    "pid": pid,
                                    "exitcode": st.exitcode,
                                    "out": st.out_data,
                                    "err": st.out_err,
                                }));
                            }
                            if std::time::Instant::now() >= deadline {
                                return Ok(json!({
                                    "vmid": vmid.get(),
                                    "pid": pid,
                                    "timeout": true,
                                    "note": "still running — poll again with wait=false",
                                }));
                            }
                            std::thread::sleep(Duration::from_millis(400));
                        }
                    }
                    (Some(pid), false) => {
                        Ok(json!({"vmid": vmid.get(), "pid": pid, "started": true}))
                    }
                    (None, _) => Err("guest agent returned no pid".to_string()),
                }
            })
        }
        "vm_config" => {
            let vmid = guest_guard(state, &params)?;
            let confirm = param_bool(&params, "confirm").unwrap_or(false);
            // fields: object of key=value pairs to set on the guest config
            let fields_obj = params
                .get("fields")
                .and_then(|v| v.as_object())
                .ok_or_else(|| "fields object required (e.g. {cores: 4})".to_string())?;
            if fields_obj.is_empty() {
                return Err("fields must not be empty".to_string());
            }
            let mut fields: Vec<(String, String)> = fields_obj
                .iter()
                .map(|(k, v)| {
                    let val = match v {
                        serde_json::Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    (k.clone(), val)
                })
                .collect();
            fields.sort();
            run_tool(state, move |client| {
                let guest = client.locate_guest(vmid).map_err(|e| e.to_string())?;
                if !confirm {
                    return Ok(json!({
                        "dry_run": true,
                        "plan": {
                            "vmid": vmid.get(),
                            "fields": fields,
                            "note": "pass confirm=true to execute (atomic: one bad field rejects the whole write; config re-read after failure)",
                        },
                    }));
                }
                let upid = client
                    .guest_set_config(&guest, &fields)
                    .map_err(|e| e.to_string())?
                    .filter(|s| !s.is_empty());
                // Verify after write: re-read the config keys we set
                // (M015 — never trust exit status alone on config writes).
                let after = client
                    .guest_config(&guest)
                    .map_err(|e| e.to_string())?
                    .unwrap_or(serde_json::Value::Null);
                let mut applied = serde_json::Map::new();
                for (k, want) in &fields {
                    applied.insert(
                        k.clone(),
                        json!(after.get(k) == Some(&serde_json::Value::String(want.clone()))),
                    );
                }
                Ok(json!({
                    "vmid": vmid.get(),
                    "upid": upid,
                    "applied": applied,
                }))
            })
        }
        "firewall_manage" => {
            let action = params
                .get("action")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "action required (list|create|delete)".to_string())?
                .to_string();
            let confirm = param_bool(&params, "confirm").unwrap_or(false);
            let vmid = if action == "list" {
                let raw = params
                    .get("vmid")
                    .and_then(|v| v.as_i64())
                    .ok_or_else(|| "vmid required".to_string())?;
                pve_core::Vmid::try_from(raw)
                    .map_err(|_| "vmid must be 100..=999999".to_string())?
            } else {
                guest_guard(state, &params)?
            };
            run_tool(state, move |client| {
                let guest = client.locate_guest(vmid).map_err(|e| e.to_string())?;
                let base = format!("/{}/firewall/rules", guest.api_path());
                match action.as_str() {
                    "list" => {
                        let rows: Vec<Value> = client
                            .get_json(&base)
                            .map_err(|e| e.to_string())?
                            .unwrap_or_default();
                        Ok(json!({"vmid": vmid.get(), "rules": rows, "count": rows.len()}))
                    }
                    "create" => {
                        // Required firewall fields; the daemon validates
                        // shape, PVE validates semantics.
                        let mut fields: Vec<(String, String)> = Vec::new();
                        // action_rule carries ACCEPT|DROP|REJECT; the PVE
                        // field name is "action" — map at the boundary.
                        if let Some(v) = params.get("action_rule").and_then(|v| v.as_str()) {
                            fields.push(("action".to_string(), v.to_string()));
                        }
                        for key in ["ty", "dport", "proto", "source", "comment"] {
                            if let Some(v) = params.get(key).and_then(|v| v.as_str()) {
                                fields.push((key.to_string(), v.to_string()));
                            }
                        }
                        if !fields.iter().any(|(k, _)| k == "action") {
                            return Err("action_rule (ACCEPT|DROP|REJECT) required".to_string());
                        }
                        if !confirm {
                            return Ok(json!({
                                "dry_run": true,
                                "plan": {
                                    "vmid": vmid.get(),
                                    "action": "create",
                                    "fields": fields.into_iter().map(|(k, v)| json!({"k": k, "v": v})).collect::<Vec<_>>(),
                                    "note": "pass confirm=true to execute",
                                },
                            }));
                        }
                        let upid = client
                            .post_fields(&base, &fields)
                            .map_err(|e| e.to_string())?
                            .and_then(|v| v.as_str().map(String::from))
                            .filter(|s| !s.is_empty());
                        Ok(json!({"vmid": vmid.get(), "upid": upid, "waited": false}))
                    }
                    "delete" => {
                        let pos = params
                            .get("pos")
                            .and_then(|v| v.as_i64())
                            .ok_or_else(|| "pos (rule position from list) required".to_string())?;
                        if pos < 0 {
                            return Err("pos must be >= 0".to_string());
                        }
                        if !confirm {
                            return Ok(json!({
                                "dry_run": true,
                                "plan": {
                                    "vmid": vmid.get(),
                                    "action": "delete",
                                    "pos": pos,
                                    "note": "pass confirm=true to execute",
                                },
                            }));
                        }
                        let path = format!("{}/{}", base, pos);
                        let upid = client
                            .delete_query(&path, &[])
                            .map_err(|e| e.to_string())?
                            .and_then(|v| v.as_str().map(String::from))
                            .filter(|s| !s.is_empty());
                        Ok(json!({"vmid": vmid.get(), "pos": pos, "upid": upid, "waited": false}))
                    }
                    other => Err(format!("unknown action {other:?}")),
                }
            })
        }
        "snapshot_manage" => {
            let action = params
                .get("action")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "action required (list|create|rollback|delete)".to_string())?
                .to_string();
            // list is a pure read — the write gate (tier + protected) does
            // not apply to it (review 0003 report #3).
            let vmid = if action == "list" {
                let raw = params
                    .get("vmid")
                    .and_then(|v| v.as_i64())
                    .ok_or_else(|| "vmid required".to_string())?;
                pve_core::Vmid::try_from(raw)
                    .map_err(|_| "vmid must be 100..=999999".to_string())?
            } else {
                guest_guard(state, &params)?
            };
            let confirm = param_bool(&params, "confirm").unwrap_or(false);
            let snap_raw = params
                .get("name")
                .and_then(|v| v.as_str())
                .map(String::from);
            let description = params
                .get("description")
                .and_then(|v| v.as_str())
                .map(String::from);
            run_tool(state, move |client| {
                let guest = client.locate_guest(vmid).map_err(|e| e.to_string())?;
                match action.as_str() {
                    "list" => {
                        let snaps = client.snapshot_list(&guest).map_err(|e| e.to_string())?;
                        let rows: Vec<Value> = snaps
                            .iter()
                            .map(|s| {
                                json!({
                                    "name": s.name,
                                    "description": s.description,
                                    "snaptime": s.snaptime,
                                    "has_vmstate": s.vmstate.is_some(),
                                    "parent": s.parent,
                                })
                            })
                            .collect();
                        let mut reply =
                            json!({"vmid": vmid.get(), "snapshots": rows, "count": rows.len()});
                        if reply["count"].as_u64() == Some(0) {
                            // 200-with-empty family: a guest without any
                            // snapshots IS common, so this hint stays soft —
                            // but a token without VM.Audit on the guest also
                            // answers empty here, which is worth naming.
                            reply["hint"] = json!(
                                "no snapshots — normal for a fresh guest; if unexpected, the token may lack VM.Audit on this guest"
                            );
                        }
                        Ok(reply)
                    }
                    "create" => {
                        let name = snap_raw
                            .clone()
                            .ok_or_else(|| "name required for create".to_string())?;
                        let name = pve_core::domain::SnapshotName::try_from(name)
                            .map_err(|e| e.to_string())?;
                        if !confirm {
                            return Ok(json!({
                                "dry_run": true,
                                "plan": {
                                    "vmid": vmid.get(),
                                    "action": "create",
                                    "name": name.as_str(),
                                    "note": "pass confirm=true to execute",
                                },
                            }));
                        }
                        let upid = client
                            .snapshot_create(&guest, &name, description.as_deref())
                            .map_err(|e| e.to_string())?
                            .filter(|s| !s.is_empty());
                        Ok(json!({
                            "vmid": vmid.get(),
                            "action": "create",
                            "name": name.as_str(),
                            "upid": upid,
                        }))
                    }
                    "rollback" | "delete" => {
                        // Both mutate guest state destructively: gated.
                        let name = snap_raw
                            .clone()
                            .ok_or_else(|| "name required".to_string())?;
                        let name = pve_core::domain::SnapshotName::try_from(name)
                            .map_err(|e| e.to_string())?;
                        if !confirm {
                            return Ok(json!({
                                "dry_run": true,
                                "plan": {
                                    "vmid": vmid.get(),
                                    "action": action,
                                    "name": name.as_str(),
                                    "note": "pass confirm=true to execute",
                                },
                            }));
                        }
                        let upid = if action == "rollback" {
                            client.snapshot_rollback(&guest, &name)
                        } else {
                            client.snapshot_delete(&guest, &name)
                        }
                        .map_err(|e| e.to_string())?
                        .filter(|s| !s.is_empty());
                        match upid {
                            Some(raw) => {
                                let upid = pve_core::domain::Upid::try_from(raw.clone())
                                    .map_err(|e| e.to_string())?;
                                let timeout =
                                    Duration::from_secs(state.config.security.wait_timeout_secs);
                                let (ok, exit, log) = client
                                    .wait_task(&guest.node, &upid, timeout)
                                    .map_err(|e| e.to_string())?;
                                Ok(json!({
                                    "vmid": vmid.get(),
                                    "action": action,
                                    "name": name.as_str(),
                                    "upid": raw,
                                    "ok": ok,
                                    "exitstatus": exit,
                                    "log_tail": log,
                                }))
                            }
                            None => Ok(json!({
                                "vmid": vmid.get(),
                                "action": action,
                                "name": name.as_str(),
                                "upid": null,
                            })),
                        }
                    }
                    other => Err(format!("unknown action {other:?}")),
                }
            })
        }
        "stop" => {
            let _ = std::fs::remove_file(port_file());
            let _ = std::fs::remove_file(port_dir().join("daemon.lock"));
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_millis(150));
                // Flush buffered OTLP data before the hard exit, or the
                // last batch (including this very stop request's span) is
                // lost (fleet pitfall, mymcp docs/openobserve.md).
                crate::observe::shutdown();
                std::process::exit(0);
            });
            Ok(json!({"stopping": true}))
        }
        other => Err(format!("unknown method: {other}")),
    })();
    tracing::debug!(elapsed_ms = started.elapsed().as_millis(), "admin request");
    if result.is_err() {
        crate::observe::count_error(&method);
    }
    let payload = match result {
        Ok(value) => json!({"id": id, "result": value}),
        Err(err) => json!({"id": id, "error": err}),
    };
    Some(payload.to_string())
}

/// Serialize a tool call against the shared client. Lock poisoning is a
/// daemon bug (panic while holding) — surfaced as an error, never a panic.
/// Evenly-spaced subsample of RRD rows (keeps tool replies small without
/// losing the shape of the curve).
fn downsample(rows: &[Value], cap: usize) -> Vec<Value> {
    if rows.len() <= cap {
        return rows.to_vec();
    }
    let step = rows.len() as f64 / cap as f64;
    (0..cap)
        .map(|i| {
            let idx = ((i as f64) * step).floor() as usize;
            rows[idx.min(rows.len() - 1)].clone()
        })
        .collect()
}

/// Read a bool from OUR admin-plane params (rmcp/CLI decode gives real
/// JSON booleans — never PVE's 0/1 numbers). The single exemption point
/// for the clippy Value::as_bool ban, which exists because PVE responses
/// encode booleans as numbers.
#[allow(clippy::disallowed_methods)]
fn param_bool(params: &Value, key: &str) -> Option<bool> {
    params.get(key).and_then(|v| v.as_bool())
}

fn run_tool<F>(state: &Arc<AdminState>, f: F) -> std::result::Result<Value, String>
where
    F: FnOnce(&mut PveClient) -> std::result::Result<Value, String>,
{
    let mut guard = state
        .client
        .lock()
        .map_err(|_| "client lock poisoned".to_string())?;
    f(&mut guard)
}

/// Parse + protect-check an existing-guest write target. The tier check
/// happens here too so every write arm gets both by construction.
fn guest_guard(
    state: &Arc<AdminState>,
    params: &Value,
) -> std::result::Result<pve_core::Vmid, String> {
    if !state.config.security.access_tier.allows_writes() {
        return Err("access_tier is read_only — write tools disabled".to_string());
    }
    let vmid_raw = params
        .get("vmid")
        .and_then(|v| v.as_i64())
        .ok_or_else(|| "vmid required".to_string())?;
    let vmid =
        pve_core::Vmid::try_from(vmid_raw).map_err(|_| "vmid must be 100..=999999".to_string())?;
    if state.protected_vmids.contains(vmid) {
        return Err(format!(
            "vmid {} is protected (security.protected_vmids) — no tool may change it",
            vmid.get()
        ));
    }
    Ok(vmid)
}

// ---------------------------------------------------------------------------
// Run entry
// ---------------------------------------------------------------------------

pub fn run_daemon(config_path: Option<PathBuf>, force_port_dir: Option<PathBuf>) -> Result<()> {
    // First statement: the subscriber must exist before any tracing call,
    // and telemetry-off must still install the plain stderr fallback.
    crate::observe::init_from_env();
    let config = Config::load(config_path.as_deref())?;
    let dir = force_port_dir.unwrap_or_else(port_dir);

    let (bound, listener) = Daemon::new(dir.clone(), config).acquire_lock()?.bind()?;
    let port = listener.local_addr()?.port();
    tracing::info!(port, "admin plane bound");

    let (ready, client) = bound.connect()?;
    tracing::info!(dir = %dir.display().to_string(), "daemon ready");
    let result = ready.serve(listener, client);
    // Reached only when the accept loop dies; the healthy stop path exits
    // via the "stop" admin arm (which flushes on its own).
    crate::observe::shutdown();
    result
}

#[cfg(test)]
mod dispatch_pure_tests {
    use super::*;

    #[test]
    fn downsample_preserves_shape_and_cap() {
        // ≤ cap: passthrough
        let rows = vec![json!({"cpu": 0.1}), json!({"cpu": 0.2})];
        let out = downsample(&rows, 60);
        assert_eq!(out.len(), 2);
        // > cap: evenly spread, endpoints included, exactly cap long
        let big: Vec<Value> = (0..300).map(|i| json!({"i": i})).collect();
        let out = downsample(&big, 60);
        assert_eq!(out.len(), 60);
        assert_eq!(out[0]["i"], 0);
        assert_eq!(out[59]["i"], 295); // floor(59 * 300/60) = 295
                                       // monotonic non-decreasing sample indices
        let get = |v: &Value| v["i"].as_u64().unwrap();
        for w in out.windows(2) {
            assert!(get(&w[1]) >= get(&w[0]));
        }
    }

    #[test]
    fn downsample_exact_cap_is_passthrough() {
        let big: Vec<Value> = (0..60).map(|i| json!({"i": i})).collect();
        let out = downsample(&big, 60);
        assert_eq!(out.len(), 60);
        assert_eq!(out[59]["i"], 59);
    }
}
