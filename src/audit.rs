use std::{
    io::Write,
    net::IpAddr,
    sync::Arc,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use rmcp::{RoleServer, service::RequestContext};
use serde::Serialize;

use crate::auth::Principal;

/// Transport identity supplied by the verified AWS event adapter, never headers.
#[derive(Clone)]
pub struct TransportIdentity {
    pub request_id: String,
    pub source_ip: IpAddr,
}

#[derive(Serialize)]
pub struct AuditEvent {
    pub timestamp_ms: u128,
    pub request_id: String,
    pub route: &'static str,
    pub event: &'static str,
    pub source_ip: Option<IpAddr>,
    pub principal: Option<Principal>,
    pub method: &'static str,
    pub tool: Option<&'static str>,
    pub outcome: &'static str,
    pub http_status: Option<u16>,
    pub duration_ms: u128,
}

pub trait AuditSink: Send + Sync {
    fn record(&self, event: &AuditEvent) -> bool;
}

pub struct StdoutAudit;
impl AuditSink for StdoutAudit {
    fn record(&self, event: &AuditEvent) -> bool {
        // One JSON line per event; no body, query, credential or skill text is logged.
        let mut output = std::io::stdout().lock();
        if serde_json::to_writer(&mut output, event).is_err() || writeln!(output).is_err() {
            eprintln!("audit write failed");
            return false;
        }
        true
    }
}

#[derive(Clone)]
pub struct AuditContext {
    pub request_id: String,
    pub route: &'static str,
    pub source_ip: Option<IpAddr>,
    pub principal: Option<Principal>,
    pub sink: Arc<dyn AuditSink>,
    pub started: Instant,
}

impl AuditContext {
    pub fn record(
        &self,
        event: &'static str,
        method: &'static str,
        tool: Option<&'static str>,
        outcome: &'static str,
        status: Option<u16>,
    ) -> bool {
        self.sink.record(&AuditEvent {
            timestamp_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |time| time.as_millis()),
            request_id: self.request_id.clone(),
            route: self.route,
            event,
            source_ip: self.source_ip,
            principal: self.principal.clone(),
            method,
            tool,
            outcome,
            http_status: status,
            duration_ms: self.started.elapsed().as_millis(),
        })
    }
}

pub fn record_tool(context: &RequestContext<RoleServer>, tool: &'static str, success: bool) {
    if let Some(parts) = context.extensions.get::<axum::http::request::Parts>()
        && let Some(audit) = parts.extensions.get::<AuditContext>()
    {
        audit.record(
            "tool_call",
            "tools/call",
            Some(tool),
            if success { "success" } else { "rejected" },
            None,
        );
    }
}
