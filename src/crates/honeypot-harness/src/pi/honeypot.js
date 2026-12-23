// Written by HoneyPot for this session, and loaded by Pi with `--extension`. Pi asks nobody before
// it uses a tool: this makes it ask HoneyPot, and plugs in the MCP servers of the agent.

const SERVERS = "HONEYPOT_PI_MCP_SERVERS";

export default function (pi) {
  const servers = JSON.parse(process.env[SERVERS] || "{}");
  // They may hold secrets: not for the commands Pi runs.
  delete process.env[SERVERS];
  for (const [name, config] of Object.entries(servers)) {
    pi.registerMcpServer(name, config);
  }

  pi.on("session_start", (_event, ctx) => {
    ctx.ui.setStatus("honeypot", "ready");
  });

  pi.on("tool_call", async (event, ctx) => {
    let allowed = false;
    try {
      const call = { id: event.toolCallId, tool: event.toolName, input: event.input };
      allowed = await ctx.ui.confirm("honeypot:permission", JSON.stringify(call), {
        signal: ctx.signal,
      });
    } catch {
      allowed = false;
    }
    if (allowed !== true) {
      return { block: true, reason: "Permission denied by HoneyPot." };
    }
  });
}
