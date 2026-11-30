// The single source of truth for the MCP-tool <-> CLI-verb mapping.
// system-lint asserts BOTH faces against this table — a new tool or verb
// that is not wired here is a red gate (the agent-exec gap was this exact
// drift, found when a consumer needed the verb and it was not there).
//
// Shape: { mcpTool: "<cluster.command [--flags]>", adminMethod, cliRoute }
//   cliRoute: a stable fragment present in the PveCliVerb dispatch arm
//             (e.g. "VmCommand::AgentExec", "run_status").

module.exports.VERB_MAP = {
  cluster_status: { cli: "cluster status", route: "ClusterCommand::Status" },
  vm_list: { cli: "cluster list [--ty] [--status]", route: "ClusterCommand::List" },
  vm_status: { cli: "vm status <vmid>", route: "VmCommand::Status" },
  vm_power: { cli: "vm start|shutdown|stop|reboot|reset|suspend|resume <vmid> [--confirm]", route: "power_call" },
  vm_create: { cli: "vm create --name --template [--new-vmid] [--confirm]", route: "VmCommand::Create" },
  vm_delete: { cli: "vm delete <vmid> [--confirm]", route: "VmCommand::Delete" },
  snapshot_manage: { cli: "vm snapshot <vmid> ...", route: "VmCommand::Snapshot" },
  vm_metrics: { cli: "vm metrics <vmid> [--timeframe]", route: "VmCommand::Metrics" },
  vm_agent: { cli: "vm agent <vmid> --what", route: "VmCommand::Agent" },
  vm_config: { cli: "vm config <vmid> --fields [--confirm]", route: "VmCommand::Config" },
  vm_agent_exec: { cli: "vm agent-exec <vmid> --command [--args] [--confirm] [--no-wait]", route: "VmCommand::AgentExec" },
  backup_manage: { cli: "vm backup <vmid> ...", route: "VmCommand::Backup" },
  firewall_manage: { cli: "vm firewall <vmid> ...", route: "VmCommand::Firewall" },
  lxc_exec: { cli: "vm exec <vmid> --command [--confirm]", route: "VmCommand::Exec" },
  storage_list: { cli: "cluster storage", route: "ClusterCommand::Storage" },
  task_status: { cli: "cluster task --upid", route: "ClusterCommand::Task" },
};
