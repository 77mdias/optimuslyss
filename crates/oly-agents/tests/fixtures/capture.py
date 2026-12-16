#!/usr/bin/env python3
"""Records CLI contract fixtures (spike S-04). Never run in CI: it calls the real,
logged-in CLIs and spends a little of the user's quota.

    capture.py ndjson  OUT -- cmd args...        # stdin lines from --stdin FILE (optional)
    capture.py jsonrpc OUT --script STEPS.json -- cmd args...

Every message is written to OUT as one JSON line, already sanitized:
  ndjson : the CLI's stdout lines, as they came.
  jsonrpc: {"dir": "send" | "recv", "msg": {...}} in the order they happened.

STEPS.json (versioned in steps/) is a list of {"method", "params", "wait"?, "notify"?}.
Strings in params may use ${OLY_*} environment variables (OLY_WORK, OLY_OUTSIDE) and
${name} taken from earlier results (sessionId, threadId). "wait" is the method of
a notification to wait for after the response (e.g. "turn/completed").
Server-to-client requests are answered by AUTO_REPLY below.

Sanitizing: home path, e-mails, UUIDs (mapped to stable fakes so correlation is
kept), long opaque tokens and account/org fields. Review the output by hand too.
"""
import json
import os
import re
import subprocess
import sys
import threading
import queue

HOME = os.path.expanduser("~")
UUID = re.compile(r"[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}")
EMAIL = re.compile(r"[\w.+-]+@[\w-]+\.[\w.-]+")
TOKEN = re.compile(r"\b[A-Za-z0-9_\-]{40,}\b")
PRIVATE_KEYS = {"email", "orgId", "orgName", "accountId", "account_id", "userId", "user_id",
                "organizationId", "organization_uuid", "workspaceName", "storedLoginOrganizationUuid"}
# Extra path prefixes to hide (e.g. the scratch dir the CLI ran in), colon-separated.
STRIP = [x for x in os.environ.get("OLY_FIXTURE_STRIP", "").split(":") if x]
HEXKEY = re.compile(r"[0-9a-f]{10,}")
# Vendor ids such as msg_01..., toolu_01..., ses_...; readable ids ("default", "allow") stay.
OPAQUE_ID = re.compile(r"[a-z]+_[A-Za-z0-9]{12,}")
ID_KEYS = {"sessionId", "session_id", "threadId", "conversation_id", "id", "tool_use_id",
           "parent_tool_use_id", "toolCallId", "callId", "itemId", "turnId"}
# ACP lists every installed skill/command of the user: keep only the first few.
MAX_COMMANDS = 5
_uuids = {}
_ids = {}
_keys = {}


def fake_uuid(m):
    return _uuids.setdefault(m.group(0).lower(), "00000000-0000-0000-0000-%012d" % (len(_uuids) + 1))


def scrub(v, key=None):
    if isinstance(v, dict):
        # Opaque hex keys (e.g. usage scope ids) become stable fakes.
        return {(_keys.setdefault(k, "scope_%d" % (len(_keys) + 1)) if HEXKEY.fullmatch(k) else k): scrub(x, k)
                for k, x in v.items()}
    if isinstance(v, list):
        return [scrub(x) for x in (v[:MAX_COMMANDS] if key == "availableCommands" else v)]
    if isinstance(v, str):
        if key in PRIVATE_KEYS and v:
            return "<redacted>"
        if key == "request_id":
            return "req_redacted"
        if key in ID_KEYS and OPAQUE_ID.fullmatch(v):
            return _ids.setdefault(v, "id_%04d" % (len(_ids) + 1))
        for prefix in STRIP:
            v = v.replace(prefix, "/work")
        v = v.replace(HOME, "/home/user")
        v = UUID.sub(fake_uuid, v)
        v = EMAIL.sub("user@example.com", v)
        return TOKEN.sub("<redacted>", v)
    return v


# Notifications that only echo the user's own setup (MCP servers, hooks, plugin
# marketplaces, host name): private and not part of the contract.
DROP_METHODS = {"mcpServer/startupStatus/updated", "hook/started", "hook/completed", "warning",
                "remoteControl/status/changed"}


def emit(out, obj):
    if (obj.get("msg") or obj).get("method") in DROP_METHODS:
        return
    out.write(json.dumps(scrub(obj), ensure_ascii=False) + "\n")
    out.flush()


def run_ndjson(out_path, cmd, stdin_file):
    stdin = open(stdin_file, "rb") if stdin_file else subprocess.DEVNULL
    p = subprocess.Popen(cmd, stdin=stdin, stdout=subprocess.PIPE, text=True)
    with open(out_path, "w") as out:
        for line in p.stdout:
            line = line.strip()
            if line:
                emit(out, json.loads(line))
    return p.wait()


AUTO_REPLY = {
    # ACP: pick the first "allow" option so the agent really tries the action
    # (the sandbox, not the agent, must stop it).
    "session/request_permission": lambda params: {"outcome": {"outcome": "selected", "optionId": next(
        (o["optionId"] for o in params.get("options", []) if o.get("kind", "").startswith("allow")),
        params.get("options", [{}])[0].get("optionId"))}},
    "item/commandExecution/requestApproval": lambda params: {"decision": "accept"},
    "item/fileChange/requestApproval": lambda params: {"decision": "accept"},
}


def run_jsonrpc(out_path, cmd, steps):
    p = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, bufsize=1)
    inbox = queue.Queue()
    threading.Thread(target=lambda: [inbox.put(l) for l in p.stdout] and inbox.put(None), daemon=True).start()
    out = open(out_path, "w")
    # ${OLY_WORK}, ${OLY_OUTSIDE}... come from the environment; ids from earlier results.
    env = {k: v for k, v in os.environ.items() if k.startswith("OLY_")}
    next_id = 0

    def send(msg):
        emit(out, {"dir": "send", "msg": msg})
        p.stdin.write(json.dumps(msg) + "\n")
        p.stdin.flush()

    def pump(until):
        while True:
            line = inbox.get(timeout=300)
            if line is None:
                raise SystemExit("CLI closed stdout")
            line = line.strip()
            if not line.startswith("{"):
                continue
            msg = json.loads(line)
            emit(out, {"dir": "recv", "msg": msg})
            if "method" in msg and "id" in msg:
                reply = AUTO_REPLY.get(msg["method"])
                if reply:
                    send({"jsonrpc": "2.0", "id": msg["id"], "result": reply(msg.get("params") or {})})
                else:
                    send({"jsonrpc": "2.0", "id": msg["id"], "error": {"code": -32601, "message": "not supported by capture"}})
            if until(msg):
                return msg

    for step in steps:
        params = json.loads(re.sub(r"\$\{(\w+)\}", lambda m: env[m.group(1)], json.dumps(step.get("params", {}))))
        if step.get("notify"):
            send({"jsonrpc": "2.0", "method": step["method"], "params": params})
            continue
        next_id += 1
        send({"jsonrpc": "2.0", "id": next_id, "method": step["method"], "params": params})
        resp = pump(lambda m, i=next_id: m.get("id") == i and "method" not in m)
        result = resp.get("result") or {}
        for k in ("sessionId",):
            if k in result:
                env[k] = result[k]
        if isinstance(result.get("thread"), dict):
            env["threadId"] = result["thread"]["id"]
        if step.get("wait"):
            pump(lambda m: m.get("method") == step["wait"])
    p.stdin.close()
    try:
        p.wait(timeout=10)
    except subprocess.TimeoutExpired:
        p.terminate()
    out.close()


def main():
    mode, out_path = sys.argv[1], sys.argv[2]
    rest = sys.argv[3:]
    sep = rest.index("--")
    opts, cmd = rest[:sep], rest[sep + 1:]
    opt = dict(zip(opts[::2], opts[1::2]))
    if mode == "ndjson":
        sys.exit(run_ndjson(out_path, cmd, opt.get("--stdin")))
    run_jsonrpc(out_path, cmd, json.load(open(opt["--script"])))


if __name__ == "__main__":
    main()
