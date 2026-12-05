//! OpenObserve telemetry (OTLP http; env-gated, zero overhead when off).
//!
//! LAN MCP fleet standard (same shape as vuln-db-server; parameters and
//! pitfalls in the mymcp repo, docs/openobserve.md):
//! - `OTEL_EXPORTER_OTLP_ENDPOINT` unset -> no-op: no providers, no
//!   network, only a plain stderr fmt subscriber (stdout stays clean for
//!   the stdio MCP channel).
//! - Set -> trace (batch OTLP), metrics (periodic reader) and logs
//!   (tracing bridge) ship to the shared OpenObserve; every service
//!   separates itself by `OTEL_SERVICE_NAME` (default: pve-mcp).
//! - `shutdown()` must run before exit or buffered data is lost; the
//!   daemon's stop arm calls it ahead of `process::exit`.
//!
//! Production pitfall (vuln-db-server 45743b9): the MetricExporter must
//! sit on the reqwest BLOCKING client — the async client panics inside
//! the PeriodicReader's export thread ("there is no reactor running")
//! and metrics silently never ship. The feature choice in Cargo.toml
//! (`reqwest-blocking-client`) is load-bearing; spans/logs are unaffected.
//!
//! Boundaries (deliberate):
//! - Only the long-lived faces init telemetry (daemon, stdio, http).
//!   One-shot verbs and `http-probe` never do: the container HEALTHCHECK
//!   spawns `http-probe` every 30s and must stay side-effect-free.
//! - The Windows daemon is spawned via WMI, which does not inherit the
//!   caller's environment; OTEL_* vars reach it only from machine-level
//!   env. They are deliberately NOT echoed through the command line —
//!   OTEL_EXPORTER_OTLP_HEADERS carries the ingest token.

use std::sync::OnceLock;

use opentelemetry::metrics::Counter;
use opentelemetry::trace::TracerProvider as _;
use opentelemetry_sdk::logs::SdkLoggerProvider;
use opentelemetry_sdk::metrics::SdkMeterProvider;
use opentelemetry_sdk::trace::SdkTracerProvider;

struct Providers {
    tracer: Option<SdkTracerProvider>,
    meter: Option<SdkMeterProvider>,
    logger: Option<SdkLoggerProvider>,
}

static PROVIDERS: OnceLock<Providers> = OnceLock::new();
static REQ_COUNTER: OnceLock<Counter<u64>> = OnceLock::new();
static ERR_COUNTER: OnceLock<Counter<u64>> = OnceLock::new();

/// The env gate, factored out for tests.
fn enabled_with(endpoint: Option<&str>) -> bool {
    endpoint.is_some_and(|v| !v.trim().is_empty())
}

fn enabled() -> bool {
    enabled_with(std::env::var("OTEL_EXPORTER_OTLP_ENDPOINT").ok().as_deref())
}

/// Env-gated init: call first in the long-lived process entry points.
/// Telemetry construction failure degrades to local-only logging — the
/// daemon must never die over observability.
pub fn init_from_env() {
    if !enabled() {
        install_fallback_subscriber();
        let _ = PROVIDERS.set(Providers {
            tracer: None,
            meter: None,
            logger: None,
        });
        return;
    }
    let init = (|| -> anyhow::Result<Providers> {
        let resource = opentelemetry_sdk::Resource::builder()
            .with_service_name(
                std::env::var("OTEL_SERVICE_NAME").unwrap_or_else(|_| "pve-mcp".into()),
            )
            .build();

        let span_exporter = opentelemetry_otlp::SpanExporter::builder()
            .with_http()
            .build()
            .map_err(|e| anyhow::anyhow!("span exporter: {e}"))?;
        let tracer_provider = SdkTracerProvider::builder()
            .with_batch_exporter(span_exporter)
            .with_resource(resource.clone())
            .build();

        let metric_exporter = opentelemetry_otlp::MetricExporter::builder()
            .with_http()
            .build()
            .map_err(|e| anyhow::anyhow!("metric exporter: {e}"))?;
        let meter_provider = SdkMeterProvider::builder()
            .with_periodic_exporter(metric_exporter)
            .with_resource(resource.clone())
            .build();
        opentelemetry::global::set_meter_provider(meter_provider.clone());
        let meter = opentelemetry::global::meter("pve-mcp");
        let _ = REQ_COUNTER.set(meter.u64_counter("pve_mcp_admin_requests").build());
        let _ = ERR_COUNTER.set(meter.u64_counter("pve_mcp_admin_errors").build());

        let log_exporter = opentelemetry_otlp::LogExporter::builder()
            .with_http()
            .build()
            .map_err(|e| anyhow::anyhow!("log exporter: {e}"))?;
        let logger_provider = SdkLoggerProvider::builder()
            .with_batch_exporter(log_exporter)
            .with_resource(resource)
            .build();

        let tracer = tracer_provider.tracer("pve-mcp");
        install_registry(tracer, &logger_provider)?;

        Ok(Providers {
            tracer: Some(tracer_provider),
            meter: Some(meter_provider),
            logger: Some(logger_provider),
        })
    })();
    match init {
        Ok(providers) => {
            let _ = PROVIDERS.set(providers);
            tracing::info!(target: "pve_mcp::observe", "OTLP telemetry enabled");
        }
        Err(err) => {
            eprintln!("pve-mcp: OTLP telemetry init failed ({err}); local-only logging");
            install_fallback_subscriber();
            let _ = PROVIDERS.set(Providers {
                tracer: None,
                meter: None,
                logger: None,
            });
        }
    }
}

/// Plain stderr logging for the telemetry-off path (same shape the stdio
/// bridge used to install itself; centralized here so no call site can
/// double-install a global subscriber).
/// Telemetry-off path keeps the quiet `warn` default: stderr stays clean
/// when the operator opted out of observability.
fn install_fallback_subscriber() {
    let filter =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into());
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .try_init()
        .ok();
}

/// Registry with the OTLP layers plus the stderr fmt layer. `try_init`:
/// a second global subscriber is a wiring bug, not a crash.
///
/// Default filter is `info`: the request span `pve_mcp_admin_request`
/// is info-level, and telemetry being ON means those spans are wanted —
/// a warn default would silently drop them and leave the traces face
/// empty. `RUST_LOG` still overrides (the Docker deployment sets
/// `debug` to ship the full span/log face).
fn install_registry(
    tracer: opentelemetry_sdk::trace::Tracer,
    logger_provider: &SdkLoggerProvider,
) -> anyhow::Result<()> {
    use tracing_subscriber::layer::SubscriberExt as _;
    use tracing_subscriber::util::SubscriberInitExt as _;
    let filter =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    let registry = tracing_subscriber::registry()
        .with(tracing_opentelemetry::layer().with_tracer(tracer))
        .with(
            opentelemetry_appender_tracing::layer::OpenTelemetryTracingBridge::new(logger_provider),
        )
        .with(
            tracing_subscriber::fmt::layer()
                .with_writer(std::io::stderr)
                .with_ansi(false),
        )
        .with(filter);
    registry
        .try_init()
        .map_err(|_| anyhow::anyhow!("global tracing subscriber already set"))
}

/// Count one admin-plane request (method = the tool or control verb).
/// No-op when telemetry was never initialized.
pub fn count_request(method: &str) {
    if let Some(c) = REQ_COUNTER.get() {
        c.add(
            1,
            &[opentelemetry::KeyValue::new(
                "admin.method",
                method.to_string(),
            )],
        );
    }
}

/// Count one admin-plane request that answered with an error.
pub fn count_error(method: &str) {
    if let Some(c) = ERR_COUNTER.get() {
        c.add(
            1,
            &[opentelemetry::KeyValue::new(
                "admin.method",
                method.to_string(),
            )],
        );
    }
}

/// Flush all providers before exit. Idempotent; safe to call from the
/// stop path ahead of `process::exit`.
pub fn shutdown() {
    if let Some(p) = PROVIDERS.get() {
        if let Some(t) = &p.tracer {
            let _ = t.shutdown();
        }
        if let Some(m) = &p.meter {
            let _ = m.shutdown();
        }
        if let Some(l) = &p.logger {
            let _ = l.shutdown();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_gate_requires_nonempty_value() {
        assert!(!enabled_with(None));
        assert!(!enabled_with(Some("")));
        assert!(!enabled_with(Some("   ")));
        assert!(enabled_with(Some("http://lan:5080/api/default")));
    }

    #[test]
    fn counters_are_noop_before_init() {
        // No init_from_env in this process: the OnceLocks are empty and
        // the counter helpers must silently do nothing.
        count_request("vm_list");
        count_error("vm_list");
    }
}
