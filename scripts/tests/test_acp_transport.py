"""Keep the optional real-adapter check tied to the scoped chat protocol."""
import json
import unittest

from check_acp_transport import STEPS, reply, tool_args


class AdapterResponses(unittest.TestCase):
    def test_only_scoped_tools_advance_the_fixture(self):
        model = {"model": "test", "input": [{}], "messages": [{}]}
        for provider in ("codex", "claude"):
            self.assertFalse(reply(provider, model, 0)[0])
        missing = dict(model, tools=[{"name": "mcp__another__summary"}])
        with self.assertRaises(ValueError):
            reply("claude", missing, 0)
        with self.assertRaises(KeyError):
            reply("codex", missing, 0)

    def test_real_response_shapes_and_required_validation(self):
        with self.assertRaises(ValueError):
            tool_args("write_plan", {"text": "missing"})
        for provider in ("claude", "codex"):
            for turn, name in enumerate(STEPS):
                service = "index" if name == "summary" else "project"
                tool = f"mcp__cutroom-{service}__{name}"
                namespace = f"mcp__cutroom_{service}"
                tools = ([{"name": tool}] if provider == "claude"
                         else [{"name": namespace, "tools": [{"name": name}]}])
                previous = [{"text": json.dumps({"validation_id": "example"})}]
                request = dict(model="test", tools=tools, input=previous, messages=previous)
                advance, stream = reply(provider, request, turn)
                self.assertTrue(advance)
                events = [json.loads(line[6:]) for line in stream.splitlines() if line.startswith(b"data: ")]
                if provider == "claude":
                    self.assertEqual(events[1]["content_block"]["name"], tool)
                    args = events[2]["delta"]["partial_json"]
                else:
                    self.assertEqual(events[1]["item"]["namespace"], namespace)
                    self.assertEqual(events[1]["item"]["name"], name)
                    args = events[2]["delta"]
                if name == "write_plan":
                    self.assertEqual(json.loads(args), {"validation_id": "example"})
