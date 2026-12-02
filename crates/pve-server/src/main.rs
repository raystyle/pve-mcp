//! pve-mcp — daemon, MCP server, CLI entry point and `pve-cli` verb host.
//!
//! Three consumption forms (know-mcp heritage): MCP stdio (Claude Code),
//! MCP HTTP (later), and CLI verbs. The verb form runs through a copied
//! binary named `pve-cli` (see `register`): the exe file stem is the
//! dispatch key — same native self-registration approach mcp2cli used for
//! Windows, internalized. Verbs mirror the MCP tools 1:1 and talk to the
//! daemon admin plane directly, no MCP protocol layer.

mod client_bridge;
mod daemon;
mod http;
mod mcp;
mod observe;

use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "pve-mcp",
    version,
    about = "Proxmox VE virtualization MCP server"
)]
struct Cli {
    /// Path to pve-mcp.toml (default: PVE_MCP_CONFIG env or exe-adjacent).
    #[arg(long, global = true)]
    config: Option<PathBuf>,

    /// Admin port-file directory (default: PVE_MCP_PORT_DIR or %APPDATA%/pve-mcp).
    /// Echoed through spawns, which do not inherit the environment.
    #[arg(long, global = true)]
    port_dir: Option<PathBuf>,

    /// `http` verb: write the actually-bound port to this file (atomic
    /// replace) so a supervisor can find a port-0 bind. Stderr stays for
    /// humans; pipes buffer it and no port can be read from there.
    #[arg(long = "port-file", global = true)]
    http_port_file: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Run the background daemon explicitly (normally auto-spawned).
    Daemon,
    /// Internal: ensure_daemon spawns  (works from both
    /// pve-mcp.exe and the pve-cli copy).
    #[command(name = "daemon-run", hide = true)]
    DaemonRun,
    /// MCP over stdio (Claude Code entry point; bridges to the daemon).
    #[command(name = "stdio")]
    Mcp,
    /// MCP over streamable HTTP (served by the daemon).
    Http,
    /// Container liveness probe: GET /healthz on the configured bind, exit 0
    /// when it answers 200 (used by the Docker HEALTHCHECK — curl in the
    /// image would cost a full package layer for one flag).
    #[command(name = "http-probe")]
    HttpProbe,
    /// Print the tool <-> CLI verb map as an agent-readable quick reference
    /// (LLMs.txt spirit: one screen, no prose).
    Llms,
    /// Environment health check: config, credentials, daemon, remote
    /// container, network (quake-mcp doctor precedent; --net pings the
    /// free /version endpoint).
    Doctor {
        /// Also probe the PVE /version endpoint (read-only, free).
        #[arg(long)]
        net: bool,
    },
    /// Daemon and PVE connection status (starts the daemon if needed).
    Status,
    /// Stop the running daemon.
    Stop,
    /// Install: copy pve-mcp (MCP stdio server) AND pve-cli (verb CLI)
    /// into the user application directory and add it to the user PATH.
    /// Replaces the old `register`. Daemon-safe; `update` is the
    /// force-overwrite form for upgrades.
    Install {
        /// Override the install directory (default: %LOCALAPPDATA%/pve-mcp).
        #[arg(long)]
        dir: Option<PathBuf>,
    },
    /// Update: overwrite an existing install. By default downloads the
    /// latest GitHub release (sha256-verified) — the update source is the
    /// published artifact, never a possibly-stale local build. `--from`
    /// installs from a local binary instead (development mode).
    #[command(alias = "upgrade")]
    Update {
        /// Override the install directory (default: %LOCALAPPDATA%/pve-mcp).
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Install from this local binary (development mode) instead of
        /// downloading the latest release.
        #[arg(long)]
        from: Option<PathBuf>,
    },
}

/// Verb CLI invoked via the `pve-cli` binary name: the register command
/// copies this binary under that name, and the exe stem is the dispatch
/// key. Verbs mirror the MCP tools 1:1 over the daemon admin plane.
#[derive(Parser)]
#[command(name = "pve-cli", version, about = "pve-mcp CLI verbs (MCP tools 1:1)")]
struct PveCliArgs {
    /// Path to pve-mcp.toml.
    #[arg(long, global = true)]
    config: Option<PathBuf>,

    /// Admin port-file directory.
    #[arg(long, global = true)]
    port_dir: Option<PathBuf>,

    /// Machine-readable envelope: {"app":"pve-cli","verb":...,"data":...}.
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: PveCliVerb,
}

#[derive(clap::Subcommand)]
pub enum PveCliVerb {
    /// Cluster-level resources (the cluster_status / vm_list tools).
    Cluster {
        #[command(subcommand)]
        command: ClusterCommand,
    },
    /// Guest (VM/container) operations — the vm_* MCP tools.
    Vm {
        #[command(subcommand)]
        command: VmCommand,
    },
    /// Daemon control.
    Daemon {
        #[command(subcommand)]
        command: DaemonCommand,
    },
    /// Internal: daemon runtime — ensure_daemon spawns `<current-exe> daemon`,
    /// and under pve-cli that exe IS pve-cli.exe (know-mcp heritage).
    #[command(hide = true)]
    DaemonRun,
}

#[derive(clap::Subcommand)]
pub enum ClusterCommand {
    /// Cluster overview: version, nodes, guest counts.
    Status,
    /// List guests (QEMU + LXC); filters narrow the table.
    List {
        /// Filter qemu | lxc.
        #[arg(long)]
        ty: Option<String>,
        /// Filter running | stopped.
        #[arg(long)]
        status: Option<String>,
    },
    /// List storages with per-node usage (the storage_list tool).
    Storage,
    /// Status and log tail of one task by UPID (the task_status tool).
    Task {
        /// The task UPID (from any long-running operation's reply).
        upid: String,
    },
}

#[derive(clap::Subcommand)]
pub enum VmCommand {
    /// Power on (ungated: changes state without destroying anything).
    Start { vmid: u32 },
    /// Graceful ACPI shutdown (gated: needs --confirm).
    Shutdown {
        vmid: u32,
        #[arg(long)]
        confirm: bool,
    },
    /// Hard power cut (gated: needs --confirm; emergency use).
    Stop {
        vmid: u32,
        #[arg(long)]
        confirm: bool,
    },
    /// Warm reboot (gated).
    Reboot {
        vmid: u32,
        #[arg(long)]
        confirm: bool,
    },
    /// Hard reset button (gated).
    Reset {
        vmid: u32,
        #[arg(long)]
        confirm: bool,
    },
    /// Pause to memory (gated).
    Suspend {
        vmid: u32,
        #[arg(long)]
        confirm: bool,
    },
    /// Unpause (ungated).
    Resume { vmid: u32 },
    /// One guest's detail: runtime + config.
    Status { vmid: u32 },
    /// Clone a template into a new VM (dry-run until --confirm).
    Create {
        /// New VM name (no whitespace, no '/').
        #[arg(long)]
        name: String,
        /// Source template vmid.
        #[arg(long)]
        template: u32,
        /// Explicit new vmid (omit = cluster next free).
        #[arg(long)]
        new_vmid: Option<u32>,
        /// Execute (without: dry-run plan).
        #[arg(long)]
        confirm: bool,
    },
    /// Destroy a stopped guest, purging disks (dry-run until --confirm;
    /// running guests are refused even with --confirm).
    Delete {
        vmid: u32,
        /// Execute (without: dry-run plan).
        #[arg(long)]
        confirm: bool,
    },
    /// Run a command in a qemu guest via the QEMU guest agent
    /// (dry-run until --confirm; protected guests require --confirm
    /// like the vm_agent_exec MCP tool).
    AgentExec {
        vmid: u32,
        /// Program to run (guest-side binary name or path).
        #[arg(long)]
        command: String,
        /// Arguments passed to the program (repeat or space-split).
        #[arg(long = "args", value_delimiter = ' ')]
        args: Vec<String>,
        /// Execute (without: dry-run plan).
        #[arg(long)]
        confirm: bool,
        /// Follow to completion; --no-wait returns the pid only.
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        wait: bool,
    },
    /// Manage guest snapshots (the snapshot_manage tool; dry-run until
    /// --confirm on create/rollback/delete).
    Snapshot {
        vmid: u32,
        /// list | create | rollback | delete.
        #[arg(long)]
        action: String,
        /// Snapshot name (create/rollback/delete).
        #[arg(long)]
        name: Option<String>,
        /// Optional description (create).
        #[arg(long)]
        description: Option<String>,
        /// Execute (without: dry-run plan).
        #[arg(long)]
        confirm: bool,
    },
    /// Historical metrics (RRD) for one guest (the vm_metrics tool).
    Metrics {
        vmid: u32,
        /// hour | day | week | month | year.
        #[arg(long)]
        timeframe: Option<String>,
    },
    /// QGA read queries: ping | osinfo | interfaces (the vm_agent tool).
    Agent {
        vmid: u32,
        /// ping | osinfo | interfaces.
        #[arg(long)]
        what: Option<String>,
    },
    /// Set guest config fields (the vm_config tool; dry-run until --confirm).
    Config {
        vmid: u32,
        /// key=value pairs to set (repeat).
        #[arg(long = "set", value_name = "KEY=VALUE")]
        fields: Vec<String>,
        /// Execute (without: dry-run plan).
        #[arg(long)]
        confirm: bool,
    },
    /// Vzdump backups (the backup_manage tool; list, or run dry-run until
    /// --confirm; restore creates a NEW vmid, never in-place).
    Backup {
        /// list | run | restore.
        #[arg(long)]
        action: String,
        vmid: Option<u32>,
        /// Storage to list on / back up to (default local).
        #[arg(long)]
        storage: Option<String>,
        /// Archive volid (restore).
        #[arg(long)]
        archive: Option<String>,
        /// New vmid for restore.
        #[arg(long)]
        new_vmid: Option<u32>,
        /// Execute (without: dry-run plan).
        #[arg(long)]
        confirm: bool,
    },
    /// Guest firewall rules (the firewall_manage tool; dry-run until
    /// --confirm on create/delete).
    Firewall {
        vmid: u32,
        /// list | create | delete.
        #[arg(long)]
        action: String,
        /// ACCEPT | DROP | REJECT (create).
        #[arg(long)]
        action_rule: Option<String>,
        /// in | out (create).
        #[arg(long)]
        ty: Option<String>,
        /// Destination port (create).
        #[arg(long)]
        dport: Option<String>,
        /// Protocol (create).
        #[arg(long)]
        proto: Option<String>,
        /// Source filter (create).
        #[arg(long)]
        source: Option<String>,
        /// Comment (create).
        #[arg(long)]
        comment: Option<String>,
        /// Rule position (delete).
        #[arg(long)]
        pos: Option<i64>,
        /// Execute (without: dry-run plan).
        #[arg(long)]
        confirm: bool,
    },
    /// Run a shell command in an LXC container via the SSH channel
    /// (the lxc_exec tool; dry-run until --confirm).
    Exec {
        vmid: u32,
        #[arg(long)]
        command: String,
        /// Execute (without: dry-run plan).
        #[arg(long)]
        confirm: bool,
    },
}

#[derive(clap::Subcommand)]
pub enum DaemonCommand {
    /// Daemon version/pid/tool count.
    Status,
    /// Stop the daemon.
    Stop,
}

/// True when this process was launched through the `pve-cli` copy (the exe
/// file stem is the dispatch key — same routing mcp2cli used for its
/// copied aliases on Windows).
/// Read a bool from a DAEMON ADMIN-PLANE reply (our own JSON — the daemon
/// normalizes PVE's 0/1 numbers to real booleans before answering). The
/// CLI-side exemption point for the clippy Value::as_bool ban; the ban
/// exists because PVE API responses encode booleans as numbers. The one
/// PVE-shaped exception, vm_list's `template` field, is daemon-normalized
/// too (vm_list maps is_template() -> bool at the boundary).
#[allow(clippy::disallowed_methods)]
fn reply_bool(reply: &serde_json::Value, key: &str) -> bool {
    reply[key].as_bool().unwrap_or(false)
}

/// The tool <-> CLI verb map, embedded at build time (tools/verb-map.json).
const VERB_MAP_JSON: &str = include_str!("../../../tools/verb-map.json");

/// Agent-readable quick reference derived from the verb map — the three-face
/// single source rendered for LLMs (quake-mcp --llms precedent).
fn print_llms() {
    let map: serde_json::Value = serde_json::from_str(VERB_MAP_JSON).expect("verb-map parses");
    let entries = map["map"].as_object().expect("map object");
    println!("# pve-mcp — tool <-> CLI verb map");
    println!();
    println!("MCP tool == CLI verb (same admin-plane route, same guardrails).");
    println!("CLI runs against the local daemon; both faces share one tool surface (17 tools).");
    println!();
    for (tool, row) in entries {
        println!("## {tool}");
        println!();
        println!("CLI: `{}`", row["cli"].as_str().unwrap_or("?"));
        println!();
    }
    println!("## notes");
    println!();
    println!("- destructive ops need `--confirm` / `confirm=true` (dry-run otherwise)");
    println!("- protected vmids are refused unconditionally (edit the config list first)");
    println!(
        "- daemon verbs: `pve-cli daemon status | stop`; container probe: `pve-mcp http-probe`"
    );
}

/// Environment health check (quake-mcp doctor precedent): config loads,
/// credentials present (never printed), daemon up, remote container
/// reachable, optional network probe against the free /version endpoint.
async fn run_doctor(net: bool) -> Result<()> {
    let mut fail = 0;

    // 1. Config (also proves credentials exist — never printed).
    let config = match pve_core::config::Config::load(None) {
        Ok(c) => {
            let auth = if c.pve.token_pair().is_some() {
                "token"
            } else if c.pve.password_pair().is_some() {
                "password"
            } else {
                "NONE"
            };
            println!("[ok] config: {} (auth: {auth})", c.pve.host);
            c
        }
        Err(e) => {
            println!("[fail] config: {e}");
            println!("doctor: failures above");
            return Ok(());
        }
    };
    let protected = config.security.protected_vmids;
    println!(
        "[ok] security: tier {:?} | protected_vmids {:?}",
        config.security.access_tier, protected
    );

    // 2. Local daemon (local mode only; remote mode reports absent).
    if daemon::is_daemon_listening() {
        println!("[ok] daemon: listening (local mode)");
    } else {
        println!("[info] daemon: not running (remote mode? the CLI needs local mode)");
    }

    // 3. Remote container healthz (if the config bind is not loopback).
    let bind = config.server.http_bind.clone();
    let host = bind.rsplit_once(':').map(|(h, _)| h).unwrap_or("127.0.0.1");
    if host != "127.0.0.1" && host != "::1" && host != "localhost" {
        let url = format!("http://{bind}/healthz");
        let agent = ureq::AgentBuilder::new()
            .timeout(std::time::Duration::from_secs(3))
            .build();
        match agent.get(&url).call() {
            Ok(r) if r.status() == 200 => println!("[ok] remote: {url} healthy"),
            other => {
                println!("[fail] remote: {url} -> {other:?}");
                fail += 1;
            }
        }
    } else {
        println!("[info] remote: bind is loopback (local-mode config)");
    }

    // 4. Network probe (opt-in; free /version endpoint).
    if net {
        let origin = format!(
            "https://{}:{}/api2/json/version",
            config.pve.host, config.pve.port
        );
        let agent = ureq::AgentBuilder::new()
            .timeout(std::time::Duration::from_secs(5))
            .build();
        let mut req = agent.get(&origin);
        if let Some((id, secret)) = config.pve.token_pair() {
            req = req.set("Authorization", &format!("PVEAPIToken={id}={secret}"));
        }
        match req.call() {
            Ok(r) => {
                let body: serde_json::Value = r.into_json().unwrap_or_default();
                println!(
                    "[ok] net: PVE {} reachable",
                    body["data"]["version"].as_str().unwrap_or("?")
                );
            }
            Err(e) => {
                println!("[fail] net: {origin} -> {e}");
                fail += 1;
            }
        }
    }

    println!(
        "{}",
        if fail == 0 {
            "doctor: all green"
        } else {
            "doctor: failures above"
        }
    );
    Ok(())
}

fn pve_cli_invoked() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .as_deref()
        == Some("pve-cli")
}

#[tokio::main]
async fn main() -> Result<()> {
    if pve_cli_invoked() {
        let args: PveCliArgs = PveCliArgs::parse();
        if let Some(dir) = args.port_dir.clone() {
            std::env::set_var("PVE_MCP_PORT_DIR", dir);
        }
        return run_cli_verb(args.config, args.json, args.command).await;
    }

    let cli = Cli::parse();
    if let Some(dir) = cli.port_dir.clone() {
        std::env::set_var("PVE_MCP_PORT_DIR", dir);
    }
    match cli.command {
        Command::Daemon | Command::DaemonRun => daemon::run_daemon(cli.config, None),
        Command::Status => run_status(cli.config).await,
        Command::Stop => run_stop().await,
        Command::Mcp => mcp::serve_stdio(cli.config).await,
        Command::Http => {
            daemon::ensure_daemon(cli.config.as_deref())?;
            http::serve(cli.config, cli.http_port_file).await
        }
        Command::HttpProbe => run_http_probe(),
        Command::Llms => {
            print_llms();
            Ok(())
        }
        Command::Doctor { net } => run_doctor(net).await,
        Command::Install { dir } => {
            run_install(dir, false, UpdateSource::Local(std::env::current_exe()?)).await
        }
        Command::Update { dir, from } => {
            let source = match from {
                Some(path) => UpdateSource::Local(path),
                None => UpdateSource::Release,
            };
            run_install(dir, true, source).await
        }
    }
}

// ---------------------------------------------------------------------------
// pve-cli verb runner
// ---------------------------------------------------------------------------

/// Liveness probe against the configured http_bind: 200 -> exit 0.
fn run_http_probe() -> Result<()> {
    let config = pve_core::config::Config::load(None)?;
    let bind = config.server.http_bind.clone();
    let url = format!("http://{bind}/healthz");
    let agent = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(2))
        .build();
    match agent.get(&url).call() {
        Ok(r) if r.status() == 200 => {
            println!("healthy");
            Ok(())
        }
        Ok(r) => bail!("healthz answered {}", r.status()),
        Err(e) => bail!("healthz unreachable at {url}: {e}"),
    }
}

async fn run_status(config: Option<PathBuf>) -> Result<()> {
    daemon::ensure_daemon(config.as_deref())?;
    let response = client_bridge::admin_request("status", serde_json::json!({}))?;
    println!("{}", serde_json::to_string_pretty(&response["result"])?);
    Ok(())
}

async fn run_stop() -> Result<()> {
    if !daemon::is_daemon_listening() {
        println!("daemon not running");
        return Ok(());
    }
    let _ = client_bridge::admin_request("stop", serde_json::json!({}));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while std::time::Instant::now() < deadline {
        if !daemon::is_daemon_listening() {
            println!("daemon stopped");
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    anyhow::bail!("daemon did not stop within 15s");
}

async fn run_cli_verb(config: Option<PathBuf>, json: bool, verb: PveCliVerb) -> Result<()> {
    use serde_json::json;
    type Renderer = Box<dyn FnOnce(&serde_json::Value) -> String>;
    let (method, params, render): (&str, serde_json::Value, Renderer) = match verb {
        PveCliVerb::Cluster {
            command: ClusterCommand::Status,
        } => (
            "cluster_status",
            json!({}),
            Box::new(|r| {
                format!(
                    "PVE {} | nodes {} | guests {} (running {}, qemu {}, lxc {})",
                    r["pve_version"].as_str().unwrap_or("?"),
                    r["nodes"].as_array().map(|a| a.len()).unwrap_or(0),
                    r["guests"]["total"].as_u64().unwrap_or(0),
                    r["guests"]["running"].as_u64().unwrap_or(0),
                    r["guests"]["qemu"].as_u64().unwrap_or(0),
                    r["guests"]["lxc"].as_u64().unwrap_or(0),
                )
            }),
        ),
        PveCliVerb::Cluster {
            command: ClusterCommand::List { ty, status },
        } => {
            let mut params = json!({});
            if let Some(ty) = ty {
                params["ty"] = json!(ty);
            }
            if let Some(status) = status {
                params["status"] = json!(status);
            }
            (
                "vm_list",
                params,
                Box::new(|r| {
                    let guests = r["guests"].as_array().cloned().unwrap_or_default();
                    let mut out = format!("{} guests:\n", r["count"].as_u64().unwrap_or(0));
                    for g in guests {
                        out.push_str(&format!(
                            "  {:>4}  {:<22} {:<8} {:<9} {:<8} {}\n",
                            g["vmid"].as_u64().unwrap_or(0),
                            g["name"].as_str().unwrap_or("?"),
                            g["ty"].as_str().unwrap_or("?"),
                            g["status"].as_str().unwrap_or("?"),
                            g["node"].as_str().unwrap_or("?"),
                            if reply_bool(&g, "template") {
                                "[tpl]"
                            } else {
                                ""
                            },
                        ));
                    }
                    out
                }),
            )
        }
        PveCliVerb::Cluster {
            command: ClusterCommand::Storage,
        } => (
            "storage_list",
            json!({}),
            Box::new(|r| {
                let rows = r["storages"].as_array().cloned().unwrap_or_default();
                let mut out = format!("{} storages:\n", r["count"].as_u64().unwrap_or(0));
                for s in rows {
                    out.push_str(&format!(
                        "  {:<14} {:<8} total {}GB used {}GB ({})\n",
                        s["storage"].as_str().unwrap_or("?"),
                        s["ty"].as_str().unwrap_or("?"),
                        s["total_gb"].as_u64().unwrap_or(0),
                        s["used_gb"].as_u64().unwrap_or(0),
                        s["content"].as_str().unwrap_or(""),
                    ));
                }
                if let Some(hint) = r["hint"].as_str() {
                    out.push_str(&format!("hint: {hint}\n"));
                }
                out
            }),
        ),
        PveCliVerb::Cluster {
            command: ClusterCommand::Task { upid },
        } => (
            "task_status",
            json!({"upid": upid}),
            Box::new(|r| {
                format!(
                    "task {}: {} {}",
                    r["upid"].as_str().unwrap_or("?"),
                    r["status"].as_str().unwrap_or("?"),
                    r["exitstatus"].as_str().unwrap_or(""),
                )
            }),
        ),
        PveCliVerb::Vm {
            command: VmCommand::Status { vmid },
        } => (
            "vm_status",
            json!({"vmid": vmid}),
            Box::new(|r| {
                format!(
                    "{} {} ({}): {} | cores {} | mem {}MB",
                    r["vmid"].as_u64().unwrap_or(0),
                    r["config"]["name"].as_str().unwrap_or("?"),
                    r["ty"].as_str().unwrap_or("?"),
                    r["current"]["status"].as_str().unwrap_or("?"),
                    r["config"]["cores"].as_u64().unwrap_or(0),
                    r["config"]["memory"]
                        .as_str()
                        .and_then(|m| m.parse::<u64>().ok())
                        .unwrap_or(r["config"]["memory"].as_u64().unwrap_or(0)),
                )
            }),
        ),
        PveCliVerb::Vm {
            command: VmCommand::Start { vmid },
        } => power_call(vmid, "start", false),
        PveCliVerb::Vm {
            command: VmCommand::Resume { vmid },
        } => power_call(vmid, "resume", false),
        PveCliVerb::Vm {
            command: VmCommand::Shutdown { vmid, confirm },
        } => power_call(vmid, "shutdown", confirm),
        PveCliVerb::Vm {
            command: VmCommand::Stop { vmid, confirm },
        } => power_call(vmid, "stop", confirm),
        PveCliVerb::Vm {
            command: VmCommand::Reboot { vmid, confirm },
        } => power_call(vmid, "reboot", confirm),
        PveCliVerb::Vm {
            command: VmCommand::Reset { vmid, confirm },
        } => power_call(vmid, "reset", confirm),
        PveCliVerb::Vm {
            command: VmCommand::Suspend { vmid, confirm },
        } => power_call(vmid, "suspend", confirm),
        PveCliVerb::Vm {
            command:
                VmCommand::Create {
                    name,
                    template,
                    new_vmid,
                    confirm,
                },
        } => {
            let mut params = json!({"name": name, "template": template, "confirm": confirm});
            if let Some(v) = new_vmid {
                params["new_vmid"] = json!(v);
            }
            (
                "vm_create",
                params,
                Box::new(|r| {
                    if reply_bool(r, "dry_run") {
                        let plan = &r["plan"];
                        format!(
                            "dry-run: clone {} -> vmid {} named {} (pass --confirm to execute)",
                            plan["source"].as_u64().unwrap_or(0),
                            plan["new_vmid"].as_u64().unwrap_or(0),
                            plan["name"].as_str().unwrap_or("?"),
                        )
                    } else {
                        format!(
                            "created vmid {}: ok={} exit={}",
                            r["new_vmid"].as_u64().unwrap_or(0),
                            reply_bool(r, "ok"),
                            r["exitstatus"].as_str().unwrap_or("?"),
                        )
                    }
                }),
            )
        }
        PveCliVerb::Vm {
            command: VmCommand::Delete { vmid, confirm },
        } => (
            "vm_delete",
            json!({"vmid": vmid, "confirm": confirm}),
            Box::new(|r| {
                if reply_bool(r, "dry_run") {
                    let plan = &r["plan"];
                    format!(
                        "dry-run: destroy vmid {} ({} on {}, {}) — pass --confirm to execute",
                        plan["vmid"].as_u64().unwrap_or(0),
                        plan["ty"].as_str().unwrap_or("?"),
                        plan["node"].as_str().unwrap_or("?"),
                        plan["status"].as_str().unwrap_or("?"),
                    )
                } else {
                    format!(
                        "destroyed: ok={} exit={}",
                        reply_bool(r, "ok"),
                        r["exitstatus"].as_str().unwrap_or("?"),
                    )
                }
            }),
        ),
        PveCliVerb::Vm {
            command:
                VmCommand::AgentExec {
                    vmid,
                    command,
                    args,
                    confirm,
                    wait,
                },
        } => (
            "vm_agent_exec",
            json!({
                "vmid": vmid,
                "command": command,
                "args": args,
                "confirm": confirm,
                "wait": wait,
            }),
            Box::new(|r| {
                if reply_bool(r, "dry_run") {
                    let plan = &r["plan"];
                    format!(
                        "dry-run: exec {:?} {:?} in vmid {}{} — pass --confirm to execute",
                        plan["command"].as_str().unwrap_or("?"),
                        plan["args"],
                        plan["vmid"].as_u64().unwrap_or(0),
                        if reply_bool(plan, "protected") {
                            " (protected)"
                        } else {
                            ""
                        },
                    )
                } else if reply_bool(r, "inconclusive") {
                    format!(
                        "inconclusive: pid {} — short-lived exec may have completed; retry",
                        r["pid"].as_u64().unwrap_or(0),
                    )
                } else if r.get("started").is_some() {
                    format!("started pid {} (no-wait)", r["pid"].as_u64().unwrap_or(0))
                } else if r.get("timeout").is_some() {
                    format!(
                        "still running: pid {} — poll again",
                        r["pid"].as_u64().unwrap_or(0),
                    )
                } else {
                    format!(
                        "exit {}: {}{}",
                        r["exitcode"].as_i64().unwrap_or(-1),
                        r["out"].as_str().unwrap_or(""),
                        r["err"].as_str().unwrap_or(""),
                    )
                }
            }),
        ),
        PveCliVerb::Vm {
            command:
                VmCommand::Snapshot {
                    vmid,
                    action,
                    name,
                    description,
                    confirm,
                },
        } => {
            let mut params = json!({"vmid": vmid, "action": action, "confirm": confirm});
            if let Some(n) = name {
                params["name"] = json!(n);
            }
            if let Some(d) = description {
                params["description"] = json!(d);
            }
            (
                "snapshot_manage",
                params,
                Box::new(|r| {
                    let result = &r["result"];
                    if result["snapshots"].is_array() {
                        let rows = result["snapshots"].as_array().cloned().unwrap_or_default();
                        let mut out =
                            format!("{} snapshots:\n", result["count"].as_u64().unwrap_or(0));
                        for s in rows {
                            out.push_str(&format!(
                                "  {:<20} created {} (vmstate {})\n",
                                s["name"].as_str().unwrap_or("?"),
                                s["snaptime"].as_i64().unwrap_or(0),
                                reply_bool(&s, "has_vmstate"),
                            ));
                        }
                        if let Some(hint) = result["hint"].as_str() {
                            out.push_str(&format!("hint: {hint}\n"));
                        }
                        return out;
                    }
                    let dry = &result["plan"];
                    if reply_bool(result, "dry_run") || dry.is_object() {
                        format!(
                            "dry-run: {} snapshot {} on vmid {} — pass --confirm to execute",
                            dry["action"].as_str().unwrap_or("?"),
                            dry["name"].as_str().unwrap_or(""),
                            result["vmid"].as_u64().unwrap_or(0),
                        )
                    } else {
                        format!(
                            "{} snapshot {}: ok={} exit={}",
                            result["action"].as_str().unwrap_or("?"),
                            result["name"].as_str().unwrap_or(""),
                            reply_bool(result, "ok"),
                            result["exitstatus"].as_str().unwrap_or(""),
                        )
                    }
                }),
            )
        }
        PveCliVerb::Vm {
            command: VmCommand::Metrics { vmid, timeframe },
        } => {
            let mut params = json!({"vmid": vmid});
            if let Some(tf) = timeframe {
                params["timeframe"] = json!(tf);
            }
            (
                "vm_metrics",
                params,
                Box::new(|r| {
                    let rows = r["data"].as_array().cloned().unwrap_or_default();
                    let mut out = format!("{} points:\n", r["points"].as_u64().unwrap_or(0));
                    for p in rows.iter().take(12) {
                        out.push_str(&format!(
                            "  cpu {} mem {} netin {} netout {}\n",
                            p["cpu"].as_f64().unwrap_or(0.0),
                            p["mem"].as_u64().unwrap_or(0),
                            p["netin"].as_u64().unwrap_or(0),
                            p["netout"].as_u64().unwrap_or(0),
                        ));
                    }
                    out
                }),
            )
        }
        PveCliVerb::Vm {
            command: VmCommand::Agent { vmid, what },
        } => {
            let mut params = json!({"vmid": vmid});
            if let Some(w) = what {
                params["what"] = json!(w);
            }
            (
                "vm_agent",
                params,
                Box::new(|r| {
                    let result = &r["result"];
                    if let Some(os) = result["osinfo"].as_object() {
                        format!(
                            "{} {} (kernel {})",
                            os["name"].as_str().unwrap_or("?"),
                            os["version"].as_str().unwrap_or(""),
                            os["kernel-version"].as_str().unwrap_or(""),
                        )
                    } else if result["ping"].is_object() {
                        "agent reachable".to_string()
                    } else if let Some(ifaces) = result["interfaces"].as_array() {
                        let mut out = format!("{} interfaces:\n", ifaces.len());
                        for i in ifaces {
                            out.push_str(&format!(
                                "  {:<12} {}\n",
                                i["name"].as_str().unwrap_or("?"),
                                i["hardware-address"].as_str().unwrap_or(""),
                            ));
                        }
                        out
                    } else {
                        serde_json::to_string(result).unwrap_or_default()
                    }
                }),
            )
        }
        PveCliVerb::Vm {
            command:
                VmCommand::Config {
                    vmid,
                    fields,
                    confirm,
                },
        } => {
            let mut obj = serde_json::Map::new();
            for f in fields {
                let (k, v) = f.split_once('=').unwrap_or((f.as_str(), ""));
                obj.insert(k.to_string(), json!(v));
            }
            (
                "vm_config",
                json!({"vmid": vmid, "fields": obj, "confirm": confirm}),
                Box::new(|r| {
                    let result = &r["result"];
                    if reply_bool(result, "dry_run") {
                        format!(
                            "dry-run: set {} fields on vmid {} — pass --confirm to execute",
                            result["plan"]["fields"].as_u64().unwrap_or(0),
                            result["plan"]["vmid"].as_u64().unwrap_or(0),
                        )
                    } else {
                        format!(
                            "config applied: {:?}",
                            result["applied"].as_array().cloned().unwrap_or_default(),
                        )
                    }
                }),
            )
        }
        PveCliVerb::Vm {
            command:
                VmCommand::Backup {
                    action,
                    vmid,
                    storage,
                    archive,
                    new_vmid,
                    confirm,
                },
        } => {
            let mut params = json!({"action": action, "confirm": confirm});
            if let Some(v) = vmid {
                params["vmid"] = json!(v);
            }
            if let Some(s) = storage {
                params["storage"] = json!(s);
            }
            if let Some(a) = archive {
                params["archive"] = json!(a);
            }
            if let Some(n) = new_vmid {
                params["new_vmid"] = json!(n);
            }
            (
                "backup_manage",
                params,
                Box::new(|r| {
                    let result = &r["result"];
                    if result["backups"].is_array() {
                        let rows = result["backups"].as_array().cloned().unwrap_or_default();
                        let mut out =
                            format!("{} backups:\n", result["count"].as_u64().unwrap_or(0));
                        for b in rows {
                            out.push_str(&format!(
                                "  {} ({} GB)\n",
                                b["volid"].as_str().unwrap_or("?"),
                                b["size"].as_u64().unwrap_or(0) / 1024 / 1024 / 1024,
                            ));
                        }
                        if let Some(hint) = result["hint"].as_str() {
                            out.push_str(&format!("hint: {hint}\n"));
                        }
                        return out;
                    }
                    if reply_bool(result, "dry_run") {
                        format!(
                            "dry-run: {} {} on vmid {} — pass --confirm to execute",
                            result["plan"]["action"].as_str().unwrap_or("?"),
                            result["plan"]["archive"].as_str().unwrap_or("to storage"),
                            result["plan"]["vmid"].as_u64().unwrap_or(0),
                        )
                    } else {
                        format!(
                            "restore vmid {}: ok={} exit={}",
                            result["new_vmid"].as_u64().unwrap_or(0),
                            reply_bool(result, "ok"),
                            result["exitstatus"].as_str().unwrap_or(""),
                        )
                    }
                }),
            )
        }
        PveCliVerb::Vm {
            command:
                VmCommand::Firewall {
                    vmid,
                    action,
                    action_rule,
                    ty,
                    dport,
                    proto,
                    source,
                    comment,
                    pos,
                    confirm,
                },
        } => {
            let mut params = json!({"vmid": vmid, "action": action, "confirm": confirm});
            for (k, v) in [
                ("action_rule", action_rule),
                ("ty", ty),
                ("dport", dport),
                ("proto", proto),
                ("source", source),
                ("comment", comment),
            ] {
                if let Some(v) = v {
                    params[k] = json!(v);
                }
            }
            if let Some(p) = pos {
                params["pos"] = json!(p);
            }
            (
                "firewall_manage",
                params,
                Box::new(|r| {
                    let result = &r["result"];
                    if result["rules"].is_array() {
                        let rows = result["rules"].as_array().cloned().unwrap_or_default();
                        let mut out = format!("{} rules:\n", result["count"].as_u64().unwrap_or(0));
                        for rule in rows {
                            out.push_str(&format!(
                                "  pos {} {} {} {} {} {}\n",
                                rule["pos"].as_i64().unwrap_or(0),
                                rule["action"].as_str().unwrap_or("?"),
                                rule["type"].as_str().unwrap_or(""),
                                rule["dport"].as_str().unwrap_or(""),
                                rule["proto"].as_str().unwrap_or(""),
                                rule["comment"].as_str().unwrap_or(""),
                            ));
                        }
                        return out;
                    }
                    if reply_bool(result, "dry_run") {
                        format!(
                            "dry-run: firewall {} on vmid {} — pass --confirm to execute",
                            result["plan"]["action"].as_str().unwrap_or("?"),
                            result["plan"]["vmid"].as_u64().unwrap_or(0),
                        )
                    } else {
                        format!(
                            "firewall {}: vmid {}",
                            result["action"].as_str().unwrap_or("?"),
                            result["vmid"].as_u64().unwrap_or(0),
                        )
                    }
                }),
            )
        }
        PveCliVerb::Vm {
            command:
                VmCommand::Exec {
                    vmid,
                    command,
                    confirm,
                },
        } => (
            "lxc_exec",
            json!({"vmid": vmid, "command": command, "confirm": confirm}),
            Box::new(|r| {
                let result = &r["result"];
                if reply_bool(result, "dry_run") {
                    format!(
                        "dry-run: exec {:?} in vmid {} — pass --confirm to execute",
                        result["plan"]["command"].as_str().unwrap_or("?"),
                        result["plan"]["vmid"].as_u64().unwrap_or(0),
                    )
                } else {
                    format!(
                        "exit {}: {}{}",
                        result["exit"].as_i64().unwrap_or(-1),
                        result["stdout"].as_str().unwrap_or(""),
                        result["stderr"].as_str().unwrap_or(""),
                    )
                }
            }),
        ),
        PveCliVerb::Daemon {
            command: DaemonCommand::Status,
        } => return run_status(config).await,
        PveCliVerb::Daemon {
            command: DaemonCommand::Stop,
        } => return run_stop().await,
        PveCliVerb::DaemonRun => return daemon::run_daemon(config, None),
    };

    daemon::ensure_daemon(config.as_deref())?;
    let response = client_bridge::admin_request(method, params)?;
    if let Some(err) = response.get("error").and_then(|e| e.as_str()) {
        bail!("{err}");
    }
    let result = response["result"].clone();
    if json {
        let envelope = json!({
            "app": "pve-cli",
            "verb": method,
            "data": result,
        });
        println!("{}", serde_json::to_string(&envelope)?);
    } else {
        print!("{}", render(&result));
        if !result.to_string().ends_with('\n') {
            println!();
        }
    }
    Ok(())
}

type VerbCall = (
    &'static str,
    serde_json::Value,
    Box<dyn FnOnce(&serde_json::Value) -> String>,
);

/// Shared power-verb wiring: every power subcommand lands here with its
/// action name and confirm flag (daemon re-checks the gate anyway).
fn power_call(vmid: u32, action: &str, confirm: bool) -> VerbCall {
    use serde_json::json;
    (
        "vm_power",
        json!({"vmid": vmid, "action": action, "confirm": confirm, "wait": true}),
        Box::new(|r| {
            if reply_bool(r, "skipped") {
                format!("skipped: {}", r["reason"].as_str().unwrap_or("?"))
            } else {
                format!(
                    "{}: ok={} exit={}",
                    r["action"].as_str().unwrap_or("?"),
                    reply_bool(r, "ok"),
                    r["exitstatus"].as_str().unwrap_or("?"),
                )
            }
        }),
    )
}

/// Rename with bounded backoff: Windows AV scanners (and indexers) can
/// hold a freshly written executable for a moment; NotFound stays fatal
/// (pnpm executable_link.rs swap_into_place form).
fn rename_with_retry(staged: &std::path::Path, dest: &std::path::Path) -> std::io::Result<()> {
    const ATTEMPTS: usize = 10;
    const BACKOFF_MS: u64 = 25;
    for attempt in 1..ATTEMPTS {
        match std::fs::rename(staged, dest) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(e),
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(
                BACKOFF_MS * u32::try_from(attempt).unwrap_or(1) as u64,
            )),
        }
    }
    std::fs::rename(staged, dest)
}

fn path_contains(dir: &std::path::Path) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|p| p == dir))
        .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// install / update — deploy into the user application directory
// ---------------------------------------------------------------------------

/// Install root (Windows): `%LOCALAPPDATA%/pve-mcp`.
#[cfg(windows)]
fn install_dir_default() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("pve-mcp"))
        .unwrap_or_else(|| pve_core::config::app_data_dir().unwrap_or_else(|| PathBuf::from(".")))
}

/// Copy both binaries into the install dir. Daemon-safety: the running
/// daemon is the same exe — stop it first, copy, restart it (config and
/// port dir are untouched, so the restart is invisible to connected
/// stdio bridges beyond a one-off reconnect).
/// Where the bytes for an install/update come from. The release variant is
/// the default for `update`: the published artifact is the truth of what
/// shipped, and a possibly-stale local build can never masquerade as one
/// (the half-old/half-new incident; rustup precedent — new bytes come from
/// the downloaded release artifact, never from current_exe).
enum UpdateSource {
    /// Local binary, copied to both install names (development mode).
    Local(PathBuf),
    /// GitHub release asset: download tar.gz + .sha256, verify, extract.
    Release,
}

/// rustc-style target triple for asset selection.
fn release_target() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => "x86_64-pc-windows-msvc",
        ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
        ("macos", "aarch64") => "aarch64-apple-darwin",
        (os, arch) => unreachable!("unsupported platform for release assets: {os}-{arch}"),
    }
}

/// Download the latest release tarball for this platform, verify it against
/// the published .sha256 sidecar, extract, and return the staging dir and
/// the release version. A mismatch aborts BEFORE anything is installed
/// (refusal before side effects; pixi-sandbox ownership-ladder precedent).
fn fetch_release_staging() -> Result<(tempfile::TempDir, String)> {
    let target = release_target();
    let (tag, version) = latest_release_tag()?;
    println!("[update] latest release: {tag}");
    let base = format!("https://github.com/raystyle/pve-mcp/releases/download/{tag}");
    let stage = format!("pve-mcp-{version}-{target}");
    let tar_url = format!("{base}/{stage}.tar.gz");
    let sum_url = format!("{base}/{stage}.tar.gz.sha256");

    let tarball: Vec<u8> = download(&tar_url).with_context(|| format!("downloading {tar_url}"))?;
    let expected: String =
        download_text(&sum_url).with_context(|| format!("downloading {sum_url}"))?;
    // sha256sum format: "<hex>  <name>" (possibly "<hex> *<name>").
    let expected = expected
        .split_whitespace()
        .next()
        .context("sha256 sidecar is empty")?
        .to_ascii_lowercase();
    let actual = {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(&tarball);
        format!("{:x}", h.finalize())
    };
    if expected != actual {
        bail!(
            "sha256 mismatch for {stage}.tar.gz: expected {expected}, got {actual} — refusing to install"
        );
    }
    println!("[update] sha256 verified ({stage}.tar.gz)");

    // Extract to a temp dir; the tarball root dir carries both binaries.
    let dir = tempfile::tempdir().context("creating extraction temp dir")?;
    {
        let gz = flate2::read::GzDecoder::new(tarball.as_slice());
        let mut archive = tar::Archive::new(gz);
        // Path traversal defense: only descend within the extraction root.
        archive.set_preserve_permissions(true);
        archive
            .unpack(dir.path())
            .context("extracting release tarball")?;
    }
    let root = dir.path().join(&stage);
    // The tarball carries ONE binary (pve-mcp); pve-cli is the install-time
    // copy of it (rustup's rustup+proxies shape).
    let exe_name = if cfg!(windows) {
        "pve-mcp.exe"
    } else {
        "pve-mcp"
    };
    if !root.join(exe_name).is_file() {
        bail!(
            "release tarball is missing {exe_name} at {}",
            root.display()
        );
    }
    Ok((dir, version))
}

/// Latest release tag + bare version (e.g. ("v0.2.1", "0.2.1")).
fn latest_release_tag() -> Result<(String, String)> {
    let body: String =
        download_text("https://api.github.com/repos/raystyle/pve-mcp/releases/latest")
            .context("querying latest release")?;
    let json: serde_json::Value =
        serde_json::from_str(&body).context("parsing latest release JSON")?;
    let tag = json
        .get("tag_name")
        .and_then(|t| t.as_str())
        .context("release JSON has no tag_name")?
        .to_string();
    let version = tag.trim_start_matches('v').to_string();
    Ok((tag, version))
}

fn download(url: &str) -> Result<Vec<u8>> {
    let agent = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(120))
        .build();
    let response = agent
        .get(url)
        .set("User-Agent", "pve-mcp-updater")
        .call()
        .map_err(|e| anyhow::Error::msg(e.to_string()))?;
    let mut bytes = Vec::new();
    use std::io::Read;
    response
        .into_reader()
        .read_to_end(&mut bytes)
        .context("reading response body")?;
    Ok(bytes)
}

fn download_text(url: &str) -> Result<String> {
    let bytes = download(url)?;
    String::from_utf8(bytes).context("response is not utf-8")
}

/// The version a binary reports for `--version` (last whitespace token);
/// the updater's own build version when the binary predates the flag
/// (old --from sources).
fn probe_version(path: &std::path::Path) -> Result<String> {
    let out = std::process::Command::new(path)
        .arg("--version")
        .output()
        .with_context(|| format!("running {} --version", path.display()))?;
    if out.status.success() {
        let text = String::from_utf8_lossy(&out.stdout);
        if let Some(last) = text.split_whitespace().last() {
            return Ok(last.to_string());
        }
    }
    Ok(env!("CARGO_PKG_VERSION").to_string())
}

async fn run_install(
    dir_override: Option<PathBuf>,
    force: bool,
    source: UpdateSource,
) -> Result<()> {
    let verb = if force { "update" } else { "install" };
    // The source: local exe, or the verified release staging root. Both
    // install names are copies of ONE verified artifact — the paired swap
    // that prevents mixed pairs by construction (the tarball carries the
    // single pve-mcp binary; pve-cli is its install-time copy, rustup's
    // rustup+proxies shape).
    // `wanted_version` is what self-check re-reads from BOTH installed
    // copies: the release tag version in release mode, or the SOURCE's own
    // --version in local mode (the updater's own build may be newer).
    let staging_dir;
    let (exe, wanted_version) = match &source {
        UpdateSource::Local(path) => {
            let exe = if cfg!(windows) && !path.extension().is_some_and(|e| e == "exe") {
                path.with_extension("exe")
            } else {
                path.clone()
            };
            let v = probe_version(&exe)?;
            (exe, v)
        }
        UpdateSource::Release => {
            let (dir, version) = fetch_release_staging()?;
            let exe_name = if cfg!(windows) {
                "pve-mcp.exe"
            } else {
                "pve-mcp"
            };
            let stage = format!("pve-mcp-{version}-{}", release_target());
            staging_dir = dir;
            (staging_dir.path().join(&stage).join(exe_name), version)
        }
    };
    let cli_src = exe.clone();
    let dir = dir_override.unwrap_or_else(install_dir_default);
    std::fs::create_dir_all(&dir).context("creating install dir")?;

    let mcp_name = if cfg!(windows) {
        "pve-mcp.exe"
    } else {
        "pve-mcp"
    };
    let cli_name = if cfg!(windows) {
        "pve-cli.exe"
    } else {
        "pve-cli"
    };
    let mcp_dest = dir.join(mcp_name);
    let cli_dest = dir.join(cli_name);

    // 1. Daemon-safety: a running daemon locks the exe (Windows) and would
    //    keep serving stale code after a copy. Stop it if it is ours.
    let was_running = daemon::is_daemon_listening();
    if was_running {
        println!("[{verb}] stopping running daemon for a clean copy...");
        let _ = run_stop().await;
    }

    // 2. Staged paired swap (self_update MoveAll form): stage BOTH copies
    //    first, then commit both renames; any failure (copy, rename, or
    //    post-commit self-check) restores the originals from deterministic
    //    backups in reverse order — the install dir never keeps a
    //    half-new/half-missing pair.
    use std::sync::atomic::{AtomicU64, Ordering};
    static STAGED_SEQ: AtomicU64 = AtomicU64::new(0);
    let pairs = [
        (&exe, &mcp_dest, "pve-mcp (MCP stdio server)"),
        (&cli_src, &cli_dest, "pve-cli (verb CLI)"),
    ];
    let backup_of = |dest: &std::path::Path| -> std::path::PathBuf {
        let seq = STAGED_SEQ.fetch_add(1, Ordering::Relaxed);
        let file_name = dest
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "binary".to_string());
        dest.with_file_name(format!(".{file_name}.{seq}.bak"))
    };
    // 2a. Back up the current installs (where they exist), stage the new
    //     bytes (copy may fail on a held target — report the holder hint).
    let mut backups: Vec<(std::path::PathBuf, std::path::PathBuf)> = Vec::new();
    for (src, dest, label) in pairs {
        let backup = backup_of(dest);
        if dest.is_file() {
            std::fs::rename(dest, &backup)
                .with_context(|| format!("backing up {}", dest.display()))?;
            backups.push((backup, dest.to_path_buf()));
        }
        let seq = STAGED_SEQ.fetch_add(1, Ordering::Relaxed);
        let file_name = dest
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "binary".to_string());
        let tmp = dest.with_file_name(format!(".{file_name}.{seq}.staged"));
        let copy_result = std::fs::copy(src, &tmp).and_then(|_| rename_with_retry(&tmp, dest));
        if let Err(err) = copy_result {
            let _ = std::fs::remove_file(&tmp);
            // Roll back: restore every backed-up original (reverse order).
            for (backup, orig) in backups.iter().rev() {
                let _ = std::fs::copy(backup, orig);
                let _ = std::fs::remove_file(backup);
            }
            return Err(anyhow::Error::new(err).context(format!(
                "installing {} — the target may be held by a running process \
                 (stop it first: pve-cli daemon stop, close pve-cli sessions)",
                dest.display()
            )));
        }
        println!("[{verb}] {label}: {}", dest.display());
    }

    // 3. PATH: add to the user PATH when missing (persisted, no admin).
    if !path_contains(&dir) {
        add_to_user_path(&dir)?;
        println!(
            "[{verb}] added {} to the user PATH (new shells pick it up)",
            dir.display()
        );
    } else {
        println!("[{verb}] {} already on PATH", dir.display());
    }

    // 4. Self-check both copies (version re-read proves the pair IS the
    //    version this updater meant to install), then bring the daemon
    //    back. ANY failure rolls the pair back from the backups — the
    //    self_delete-a-failed-copy behavior deleted one half of the pair
    //    (the pve-cli-removed incident), which the rollback replaces.
    let mut failure: Option<String> = None;
    for (dest, label) in [(&mcp_dest, "pve-mcp"), (&cli_dest, "pve-cli")] {
        let status = std::process::Command::new(dest)
            .arg("--version")
            .output()
            .context(format!("spawning {} for self-check", dest.display()));
        match status {
            Ok(out) if out.status.success() => {
                let text = String::from_utf8_lossy(&out.stdout);
                if !text.contains(wanted_version.as_str()) {
                    failure = Some(format!(
                        "{label} copy reports wrong version (wanted {wanted_version}, got {})",
                        text.trim()
                    ));
                    break;
                }
                println!("[{verb}] self-check ok: {label} ({wanted_version})");
            }
            other => {
                failure = Some(format!("{label} copy failed self-check: {other:?}"));
                break;
            }
        }
    }
    if let Some(why) = failure {
        // Roll back BOTH files to their backups (reverse order), keep the
        // daemon stopped (it was stopped for this update), and report.
        for (backup, orig) in backups.iter().rev() {
            let _ = std::fs::remove_file(orig);
            let _ = std::fs::rename(backup, orig);
        }
        bail!("{why} — install rolled back to the previous pair");
    }
    for (backup, _) in &backups {
        let _ = std::fs::remove_file(backup);
    }
    if was_running {
        println!("[{verb}] restarting daemon...");
        daemon::ensure_daemon(None)?;
        println!("[{verb}] daemon restarted on the new build");
    }
    println!("[{verb}] done — version {}", env!("CARGO_PKG_VERSION"));
    Ok(())
}

/// Append one directory to the USER path in the registry (HKCU
/// Environment\Path) and broadcast WM_SETTINGCHANGE so new shells see it
/// without a re-login. Existing entries are never touched.
#[cfg(windows)]
fn add_to_user_path(dir: &std::path::Path) -> Result<()> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_EXPAND_SZ};
    use winreg::{RegKey, RegValue};
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let env = hkcu.open_subkey_with_flags("Environment", KEY_READ | KEY_SET_VALUE)?;
    // Only ERROR_FILE_NOT_FOUND means "no PATH yet"; any other failure
    // (corrupt data, wrong type) must propagate — writing back a
    // default-empty value would WIPE the user's PATH (vite-plus review).
    let existing: String = match env.get_value("Path") {
        Ok(val) => val,
        Err(e) if e.raw_os_error() == Some(2) => String::new(),
        Err(e) => return Err(e.into()),
    };
    let dir_norm = dir.to_string_lossy().trim_end_matches('\\').to_string();
    let already = existing
        .split(';')
        .any(|entry| entry.trim_end_matches('\\').eq_ignore_ascii_case(&dir_norm));
    if already {
        return Ok(());
    }
    let next = if existing.is_empty() {
        dir_norm.clone()
    } else {
        format!("{dir_norm};{existing}")
    };
    // REG_EXPAND_SZ keeps %VARIABLE% entries expandable (vite-plus form).
    env.set_raw_value(
        "Path",
        &RegValue {
            vtype: REG_EXPAND_SZ,
            bytes: next
                .encode_utf16()
                .chain(std::iter::once(0))
                .flat_map(|c| c.to_le_bytes())
                .collect(),
        },
    )?;
    // Broadcast so Explorer/new terminals notice without re-login.
    const HWND_BROADCAST: usize = 0xFFFF;
    const WM_SETTINGCHANGE: u32 = 0x001A;
    const SMTO_ABORTIFHUNG: u32 = 0x0002;
    #[allow(unsafe_code)]
    // SAFETY: SendMessageTimeoutW with a registered-string lParam; read-only
    // broadcast, no handle ownership involved.
    unsafe {
        let mut result: usize = 0;
        windows_sys::Win32::UI::WindowsAndMessaging::SendMessageTimeoutW(
            HWND_BROADCAST as _,
            WM_SETTINGCHANGE,
            0,
            c"Environment".as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            2000,
            &mut result,
        );
    }
    Ok(())
}

/// Unix install root: `~/.local/bin` is the de-facto user bin dir
/// (XDG; already on PATH for most distros).
#[cfg(not(windows))]
fn install_dir_default() -> PathBuf {
    std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join(".local/bin"))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Unix PATH helper: `~/.local/bin` is conventionally already on PATH;
/// otherwise print the export line (shell-specific persistence is the
/// user's domain — we never edit rc files).
#[cfg(not(windows))]
fn add_to_user_path(dir: &std::path::Path) -> Result<()> {
    let on_path = std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|p| p == dir))
        .unwrap_or(false);
    if on_path {
        return Ok(());
    }
    println!(
        "note: add this to your shell profile: export PATH=\"{}:$PATH\"",
        dir.display()
    );
    Ok(())
}
