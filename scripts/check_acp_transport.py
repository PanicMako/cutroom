"""Test-only provider endpoints for the installed Codex and Claude ACP adapters.

No model or real login participates. Only the synthetic xtask chat project
is used. The client, adapter, stdio MCP relays, approvals and edits are real.
"""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import subprocess
import sys
import tempfile
import threading

from releases import DIST, ROOT

STEPS = ("summary", "get_brief", "get_plan", "validate_plan", "write_plan", "get_plan")
FINISH = "Saved the lower third."
NATIVE_REQUEST = "Add Deep focus at 0:04 for 0.5 s"


def has_user_message(body, provider, text):
    for message in body.get("messages" if provider == "claude" else "input", []):
        if message.get("role") != "user":
            continue
        content = message.get("content", [])
        if isinstance(content, str):
            if text in content:
                return True
        elif any(isinstance(item, dict) and item.get("type") in ("text", "input_text")
                 and text in item.get("text", "") for item in content):
            return True
    return False


def validation_result(provider, body, turn):
    """Locate the actual validate_plan result even if later messages are appended."""
    if provider == "claude":
        for message in reversed(body["messages"]):
            if message.get("role") != "user":
                continue
            for part in message.get("content", []):
                if (isinstance(part, dict) and part.get("type") == "tool_result"
                        and part.get("tool_use_id") == f"toolu_{turn}" and not part.get("is_error")):
                    return part
    else:
        for item in reversed(body["input"]):
            if item.get("type") == "function_call_output" and item.get("call_id") == f"call_{turn}":
                return item
    raise ValueError("Missing response to validate_plan")


def tool_args(name, previous):
    if name == "get_plan":
        return {"id": "v1"}
    if name == "validate_plan":
        change = {"op": "add_graphic", "at_s": 4, "duration_s": 0.5,
                  "text": "Deep focus", "kind": "lower_third"}
        return {"revision": {"id": "v1", "changes": [change]}}
    if name == "write_plan":
        # Use the capability issued by the MCP server on the preceding turn.
        # Never print a result, message body or grant.
        match = re.search(r'"validation_id"\s*:\s*"([a-zA-Z0-9_-]+)"', str(previous))
        if not match:
            raise ValueError("The adapter did not return the validation result")
        return {"validation_id": match[1]}
    return {}


def claude_events(model, turn, step):
    message = dict(type="message", id=f"msg_{turn}", model=model, role="assistant",
                   content=[], stop_reason=None, stop_sequence=None, usage=dict(input_tokens=256, output_tokens=1))
    yield "message_start", dict(message=message)
    if step:
        name, args = step
        block = dict(type="tool_use", id=f"toolu_{turn}", name=name, input={})
        yield "content_block_start", dict(index=0, content_block=block)
        yield "content_block_delta", dict(index=0, delta=dict(type="input_json_delta", partial_json=json.dumps(args)))
    else:
        yield "content_block_start", dict(index=0, content_block=dict(type="text", text=""))
        for part in ("Saved ", "the lower third."):
            yield "content_block_delta", dict(index=0, delta=dict(type="text_delta", text=part))
    yield "content_block_stop", dict(index=0)
    yield "message_delta", dict(delta=dict(stop_reason="tool_use" if step else "end_turn", stop_sequence=None),
                                usage=dict(output_tokens=9))
    yield "message_stop", {}


def codex_events(model, turn, step):
    message = dict(id=f"resp_{turn}", object="response", model=model, status="in_progress", output=[])
    yield "response.created", dict(response=message)
    if step:
        namespace, name, args = step
        item = dict(type="function_call", id=f"fc_{turn}", call_id=f"call_{turn}", namespace=namespace,
                    name=name, arguments=json.dumps(args), status="completed")
        yield "response.output_item.added", dict(output_index=0, item=dict(item, arguments="", status="in_progress"))
        yield "response.function_call_arguments.delta", dict(output_index=0, item_id=item["id"], delta=item["arguments"])
        yield "response.function_call_arguments.done", dict(output_index=0, item_id=item["id"], arguments=item["arguments"])
    else:
        content = dict(type="output_text", text=FINISH, annotations=[])
        item = dict(type="message", id="msg_1", role="assistant", status="completed", content=[content])
        ref = dict(output_index=0, content_index=0, item_id=item["id"])
        yield "response.output_item.added", dict(output_index=0, item=dict(item, content=[], status="in_progress"))
        yield "response.content_part.added", dict(**ref, part=dict(content, text=""))
        yield "response.output_text.delta", dict(**ref, delta=FINISH)
        yield "response.output_text.done", dict(**ref, text=FINISH)
        yield "response.content_part.done", dict(**ref, part=content)
    yield "response.output_item.done", dict(output_index=0, item=item)
    usage = dict(input_tokens=100, output_tokens=33, total_tokens=133)
    yield "response.completed", dict(response=dict(message, status="completed", output=[item], usage=usage))


def reply(provider, body, turn):
    tools = {t["name"]: t for t in body.get("tools", []) if t.get("name", "").startswith("mcp__")}
    # Adapters can make a second, unrelated request to label the conversation.
    if not tools:
        turn = -1
    step = None
    if 0 <= turn < len(STEPS):
        name = STEPS[turn]
        service = "index" if name == "summary" else "project"
        previous = validation_result(provider, body, turn - 1) if name == "write_plan" else None
        if provider == "claude":
            tool = f"mcp__cutroom-{service}__{name}"
            if tool not in tools:
                raise ValueError("Missing Claude tool")
            step = tool, tool_args(name, previous)
        else:
            namespace = f"mcp__cutroom_{service}"
            if name not in {t["name"] for t in tools[namespace]["tools"]}:
                raise ValueError("Missing Codex tool")
            step = namespace, name, tool_args(name, previous)
    events = claude_events if provider == "claude" else codex_events
    parts = []
    for n, (event, fields) in enumerate(events(body["model"], turn, step)):
        if provider == "codex":
            fields["sequence_number"] = n
        packet = json.dumps(dict(type=event, **fields))
        parts.append(f"event: {event}\ndata: {packet}\n\n")
    return bool(tools), "".join(parts).encode()


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def send(self, data, mime="application/json", status=200):
        self.send_response(status)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        self.send(b"{}", status=404)

    def do_POST(self):
        if self.path.startswith("/v1/messages/count_tokens"):
            self.send(b'{"input_tokens":256}')
            return
        if self.path.split("?")[0] not in ("/v1/responses", "/v1/messages"):
            self.send(b"{}", status=404)
            return
        try:
            length = int(self.headers.get("Content-Length", 0))
            if not 0 < length <= 4 * 1024 * 1024:
                raise ValueError("Unexpected request length")
            body = json.loads(self.rfile.read(length))
            if not body.get("stream"):
                self.send(b'{"type":"message","content":[{"type":"text","text":"Title"}],"stop_reason":"end_turn"}')
                return
            with self.server.lock:
                advance, data = reply(self.server.provider, body, self.server.turn)
                if (self.server.native and advance and self.server.turn == 0
                        and not has_user_message(body, self.server.provider, NATIVE_REQUEST)):
                    raise ValueError("The composer request did not reach the adapter")
                self.server.turn += int(advance)
            self.send(data, "text/event-stream")
        except (KeyError, IndexError, TypeError, ValueError):
            self.server.failed = True
            self.send(b'{"error":{"message":"Unexpected fixture request"}}', status=400)


def environment(home, base, provider):
    # Do not inherit provider keys, agent configuration, project or user profiles.
    env = {k: v for k, v in os.environ.items() if k.upper() in {"SYSTEMROOT", "WINDIR", "COMSPEC", "PATHEXT"}}
    paths = [str(DIST / "media-tools/bin")]
    paths.extend(str(Path(exe).parent) for name in ["node", "ffmpeg", "ffprobe"] if (exe := shutil.which(name)))
    env.update(dict.fromkeys(["HOME", "TMPDIR", "TEMP", "TMP", "USERPROFILE", "LOCALAPPDATA", "APPDATA"], str(home)))
    env.update(USER="cutroom-test", LANG="en_US.UTF-8", PATH=os.pathsep.join([*paths, os.defpath]),
               CUTROOM_DATA_DIR=str(home / "profile"), NO_BROWSER="1", NO_PROXY="127.0.0.1,localhost",
               HTTP_PROXY="http://127.0.0.1:9", HTTPS_PROXY="http://127.0.0.1:9")
    if provider == "claude":
        # The SDK expects an auth header even for a local stub. This random
        # value is generated in memory and is never a provider credential.
        env.update(CLAUDE_CONFIG_DIR=str(home / "claude"), CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1",
                   DISABLE_TELEMETRY="1", DISABLE_AUTOUPDATER="1", ENABLE_TOOL_SEARCH="false",
                   ANTHROPIC_BASE_URL=base, ANTHROPIC_API_KEY=secrets.token_hex(24))
    else:
        folder = home / "codex"
        folder.mkdir()
        env.update(CODEX_HOME=str(folder), OPENAI_BASE_URL=f"{base}/v1")
        (folder / "config.toml").write_text(
            'model_provider = "fixture"\nmodel = "gpt-5.4"\n[model_providers.fixture]\n'
            f'name = "Fixture"\nbase_url = "{base}/v1"\nwire_api = "responses"\nrequires_openai_auth = false\n')
    return env


def check(xtask, provider, adapter, mode=None):
    if mode not in (None, "--native"):
        raise ValueError("Expected --native or no option")
    if provider not in {"claude", "codex"} or not Path(adapter).is_file():
        raise ValueError("Choose the installed Codex or Claude adapter")
    with tempfile.TemporaryDirectory() as folder, ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        home = Path(folder).resolve()
        env = environment(home, f"http://127.0.0.1:{server.server_port}", provider)
        if mode:
            # Only pass the desktop session to the native check. Keep provider
            # credentials, preferences and the user's real home out of scope.
            for key in ("DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY", "XDG_RUNTIME_DIR", "XDG_SESSION_TYPE",
                        "DBUS_SESSION_BUS_ADDRESS", "VK_DRIVER_FILES", "LP_NUM_THREADS", "WGPU_BACKEND",
                        "CUTROOM_REVIEW_LIGHT", "CARGO_TARGET_DIR"):
                if key in os.environ:
                    env[key] = os.environ[key]
            env["CUTROOM_NATIVE_TRANSPORT"] = provider
            # Exposing a common npm or package-manager bin directory also
            # discovers unrelated global agents, even with an empty HOME.
            runtime = home / "bin"
            runtime.mkdir()
            for name in ("node", "ffmpeg", "ffprobe"):
                if exe := shutil.which(name):
                    if os.name == "nt":
                        shutil.copyfile(exe, runtime / (name + ".exe"))
                    else:
                        (runtime / name).symlink_to(exe)
            env["PATH"] = os.pathsep.join([str(runtime), str(DIST / "media-tools/bin"), os.defpath])
        agents = home / "profile/agents"
        agents.mkdir(parents=True)
        ident = f"{provider}-local-fixture"
        record = dict(name=f"{provider} ACP (synthetic responses)", id=ident, command=adapter, args=[])
        (agents / "custom.json").write_text(json.dumps([record]))
        server.turn, server.failed = 0, False
        server.native = bool(mode)
        server.provider, server.lock = provider, threading.Lock()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            subprocess.run([xtask, "chat-check", "--real", "--agent", ident], env=env, cwd=ROOT,
                           stdin=subprocess.DEVNULL, check=True, timeout=120)
        finally:
            server.shutdown()
        if server.failed or server.turn != len(STEPS) + 1:
            raise RuntimeError(f"Unexpected {provider} fixture exchange at step {server.turn}")
        print(f"Verified {provider} adapter and six MCP operations with synthetic responses. No live model.", flush=True)


if __name__ == "__main__":
    check(*sys.argv[1:])
