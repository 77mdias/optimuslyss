import type { McpServer } from "../../api/bindings";
import type { T } from "../../i18n";
import type { Status } from "../../components/ui/misc";

/** `StatusLabel` of an MCP server state (design 5.11 table). */
export function mcpStatus(t: T, s: Pick<McpServer, "state" | "attempt" | "tools_count">): { status: Status; text: string } {
  const count = s.tools_count ?? 0;
  switch (s.state) {
    case "stopped":
      return { status: "stopped", text: t("mcp.status.stopped") };
    case "unknown":
      return { status: "stopped", text: t("mcp.status.unknown") };
    case "starting":
      return { status: "busy", text: t("mcp.status.starting") };
    case "checking":
      return { status: "busy", text: t("mcp.status.checking") };
    case "restarting":
      return { status: "busy", text: t("mcp.status.restarting", { attempt: s.attempt ?? 1 }) };
    case "running":
      return { status: "ok", text: t("mcp.status.running", { count }) };
    case "reachable":
      return { status: "ok", text: t("mcp.status.reachable", { count }) };
    case "failed":
      return { status: "error", text: t("mcp.status.failed") };
    case "unreachable":
      return { status: "error", text: t("mcp.status.unreachable") };
    case "auth_failed":
      return { status: "error", text: t("mcp.status.auth_failed") };
  }
}
