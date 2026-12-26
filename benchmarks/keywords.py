"""Lets a model turn the questions into keywords, as memotide asks agents to do.

The model sees the questions and the description of the `query` argument, but no memories.
"""

import argparse
import concurrent.futures
import json
import pathlib
import subprocess

import run

BATCH = 40
WORKERS = 6


def description(memotide):
    """What agents are told about the argument, read from the server itself."""
    server = run.Server([memotide, "--db", "/dev/shm/memotide-keywords.sqlite", "mcp"], {})
    tools = {tool["name"]: tool for tool in server.ask("tools/list")["tools"]}
    server.close()
    return tools["memory_recall"]["inputSchema"]["properties"]["query"]["description"]


def convert(batch, task):
    numbered = "\n".join(f"{index}. {question}" for index, question in enumerate(batch))
    prompt = f"""You fill in the `query` argument of a memory search tool for each question below.
Description of the argument: {task}
Reply only with a JSON object that maps each number, as a string, to its query as a string.

{numbered}"""
    command = ["claude", "-p", "--model", arguments.model, "--tools", "", "--strict-mcp-config"]
    reply = subprocess.run(command, input=prompt, capture_output=True, text=True, check=True).stdout
    queries = json.loads(reply[reply.index("{") : reply.rindex("}") + 1])
    return {run.key_of(question): queries[str(index)] for index, question in enumerate(batch)}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--data", default="locomo10.json")
    parser.add_argument("--memotide", default="memotide")
    parser.add_argument("--model", default="haiku")
    parser.add_argument("--output", default="keywords.json")
    arguments = parser.parse_args()
    output = pathlib.Path(arguments.output)
    done = json.loads(output.read_text()) if output.exists() else {}
    asked = [question for _, questions in run.conversations(arguments.data) for question, _ in questions]
    open_ones = [question for question in dict.fromkeys(asked) if run.key_of(question) not in done]
    batches = [open_ones[start : start + BATCH] for start in range(0, len(open_ones), BATCH)]
    task = description(arguments.memotide)
    with concurrent.futures.ThreadPoolExecutor(WORKERS) as pool:
        for answer in concurrent.futures.as_completed([pool.submit(convert, batch, task) for batch in batches]):
            done |= answer.result()
            output.write_text(json.dumps(done, indent=0, ensure_ascii=False, sort_keys=True) + "\n")
