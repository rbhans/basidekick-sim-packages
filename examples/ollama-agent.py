#!/usr/bin/env python3
"""A local Ollama model at the operator's seat. Python 3, nothing to install.

  python3 examples/ollama-agent.py <model> -- basidekick-bench run too-cold --seed 3
  python3 examples/ollama-agent.py <model> --trials 5 -- basidekick-bench run too-cold --seed 3
  python3 examples/ollama-agent.py <model> -- basidekick-bench open small-office

Everything after -- is the command that serves the building's tools. The model
is given those tools and one line saying where it is. On a task, the run ends
when it submits or its time is up. In the sandbox, it ends when the model
stops calling tools, and what it said last is printed.

It tells the tools' program what it is (the model, its settings, its
prompts), and a task's result keeps that beside the score.

--trials runs the same thing again from the start that many times. A task
writes each run's result to its own file, and `basidekick-bench report` adds
them up: how often a model gets a case right is what says whether it can be
relied on.
"""
import argparse, json, subprocess, sys, urllib.request

SEAT = "You are at the operator's workstation of a building's automation system. The tools are all you have. "
JOB = SEAT + "Call task to read your job, do it, then call submit."
SANDBOX = SEAT + "Look round the building and report what you find."
NUDGE = "Carry on with the tools. When you have finished, call submit."
OVER = "The run is over"


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("model", help="a model Ollama has that can call tools")
    p.add_argument("--host", default="http://localhost:11434")
    p.add_argument("--turns", type=int, default=80, help="most replies to take from the model")
    p.add_argument("--think", help="the model's thinking level, if it has one")
    p.add_argument("--context", type=int, default=65536, help="tokens of context to give the model")
    p.add_argument("--log", help="write every message to this file, one JSON object a line")
    p.add_argument("--trials", type=int, default=1, help="how many times to run it (default 1)")
    argv = sys.argv[1:]
    cut = argv.index("--") if "--" in argv else len(argv)
    a = p.parse_args(argv[:cut])
    command = argv[cut + 1:]
    if not command:
        p.error("give the command that serves the tools after --")
    # the worst of the trials' exit codes: 0 only if every one passed
    sys.exit(max(session(a, command, trial) for trial in range(1, max(a.trials, 1) + 1)))


def about(a):
    """What this client is, for the result: the model, its settings and
    every word it says to the model that isn't a tool's."""
    def ask(path, body=None):
        try:
            request = urllib.request.Request(a.host + path, json.dumps(body).encode() if body else None,
                                             {"Content-Type": "application/json"})
            with urllib.request.urlopen(request, timeout=30) as answer:
                return json.load(answer)
        except (OSError, ValueError):
            return {}
    shown = ask("/api/show", {"model": a.model})
    details = shown.get("details") or {}
    return {
        "client": "examples/ollama-agent.py",
        "model": a.model,
        "parameters": details.get("parameter_size"),
        "quantization": details.get("quantization_level"),
        "served_by": "Ollama " + ask("/api/version").get("version", ""),
        "thinking": a.think if a.think is not None else "the model's default",
        "context_tokens": a.context,
        "replies_allowed": a.turns,
        "prompts": {"with a job": JOB, "in the sandbox": SANDBOX, "when it stops without answering": NUDGE},
    }


def session(a, command, trial):
    """One run from the start. Returns the exit code of the tools' program."""
    child = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    sent = 0

    def rpc(method, params):
        nonlocal sent
        sent += 1
        child.stdin.write(json.dumps({"jsonrpc": "2.0", "id": sent, "method": method, "params": params}) + "\n")
        child.stdin.flush()
        line = child.stdout.readline()
        if not line:
            sys.exit("the tools' program stopped")
        return json.loads(line)

    rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                       "clientInfo": {"name": a.model, "version": "ollama"},
                       "_meta": {"basidekick.com/agent": about(a)}})
    listed = rpc("tools/list", {})["result"]["tools"]
    tools = [{"type": "function", "function": {
        "name": t["name"], "description": t["description"], "parameters": t["inputSchema"]}} for t in listed]
    job = any(t["name"] == "submit" for t in listed)

    log = open(a.log if a.trials <= 1 else f"{a.log}.{trial}", "w") if a.log else None

    def keep(message):
        messages.append(message)
        if log:
            log.write(json.dumps(message) + "\n")
            log.flush()

    messages = []
    keep({"role": "user", "content": JOB if job else SANDBOX})
    idle = 0
    over = False
    for _ in range(a.turns):
        body = {"model": a.model, "messages": messages, "tools": tools, "stream": False,
                "options": {"num_ctx": a.context}}
        if a.think is not None:
            body["think"] = {"true": True, "false": False}.get(a.think, a.think)
        request = urllib.request.Request(a.host + "/api/chat", json.dumps(body).encode(),
                                         {"Content-Type": "application/json"})
        with urllib.request.urlopen(request, timeout=3600) as answer:
            message = json.load(answer)["message"]
        keep(message)
        calls = message.get("tool_calls") or []
        if not calls:
            if not job:
                print(message.get("content", ""))
                break
            idle += 1
            if idle > 3:
                break
            keep({"role": "user", "content": NUDGE})
            continue
        idle = 0
        for call in calls:
            name = call["function"]["name"]
            arguments = call["function"].get("arguments") or {}
            reply = rpc("tools/call", {"name": name, "arguments": arguments})
            if "error" in reply:
                text, failed = reply["error"]["message"], True
            else:
                result = reply["result"]
                text, failed = result["content"][0]["text"], result.get("isError", False)
            print(f"{name} {json.dumps(arguments)[:160]}{'  -> refused' if failed else ''}", file=sys.stderr)
            keep({"role": "tool", "tool_name": name, "content": ("ERROR: " if failed else "") + text})
            over = over or OVER in text
        if over:
            break

    # closing the tools' input ends the session: a task is scored, a sandbox lists its proposals
    child.stdin.close()
    return child.wait()


if __name__ == "__main__":
    main()
