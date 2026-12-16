"""Keep the optional real-adapter check tied to the scoped chat protocol."""
import json
import unittest

from check_acp_transport import NATIVE_REQUEST, STEPS, has_user_message, reply, tool_args, validation_result


class AdapterResponses(unittest.TestCase):
    def test_native_composer_text_must_arrive_in_the_users_message(self):
        for provider, key, kind in [("codex", "input", "input_text"), ("claude", "messages", "text")]:
            text = {"type": kind, "text": f"Question\n{NATIVE_REQUEST}"}
            call = {key: [{"role": "assistant", "content": [text]},
                          {"role": "user", "content": [{"type": "tool_result", "text": NATIVE_REQUEST}]}]}
            self.assertFalse(has_user_message(call, provider, NATIVE_REQUEST))
            call[key].append({"role": "user", "content": [text]})
            self.assertTrue(has_user_message(call, provider, NATIVE_REQUEST))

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
                result = json.dumps({"validation_id": "example"})
                unrelated = json.dumps({"validation_id": "unrelated"})
                messages = [
                    {"role": "user", "content": [{"type": "tool_result", "tool_use_id": f"toolu_{turn - 1}",
                                                  "content": result}]},
                    {"role": "system", "content": unrelated},
                ]
                items = [
                    {"type": "function_call_output", "call_id": f"call_{turn - 1}", "output": result},
                    {"type": "function_call_output", "call_id": "call_other", "output": unrelated},
                ]
                request = dict(model="test", tools=tools, input=items, messages=messages)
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

    def test_validate_result_must_belong_to_the_expected_call(self):
        body = {"messages": [{"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "toolu_3", "is_error": True},
            {"type": "tool_result", "tool_use_id": "toolu_7"},
        ]}], "input": [{"type": "function_call_output", "call_id": "call_7"}]}
        for provider in ("claude", "codex"):
            with self.assertRaises(ValueError):
                validation_result(provider, body, 3)
