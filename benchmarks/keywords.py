"""Lets a model turn the questions into keywords, as memotide asks agents to do.

The model sees the questions and the description of the `query` argument, but no memories.
"""

import generate
import run

BATCH = 40


def description(memotide):
    """What agents are told about the argument, read from the server itself."""
    server = run.Server([memotide, "--db", "/dev/shm/memotide-keywords.sqlite", "mcp"], {})
    tools = {tool["name"]: tool for tool in server.ask("tools/list")["tools"]}
    server.close()
    return tools["memory_recall"]["inputSchema"]["properties"]["query"]["description"]


if __name__ == "__main__":
    arguments = generate.options(__doc__, "keywords.json").parse_args()
    task = f"""You fill in the `query` argument of a memory search tool for each question below.
Description of the argument: {description(arguments.memotide)}"""
    asked = [question for _, questions in run.conversations(arguments.data) for question, _ in questions]
    groups = [list(dict.fromkeys(asked))]
    generate.fill(
        arguments.output, run.key_of, groups, BATCH, lambda lines: generate.answers(arguments.model, task, lines)
    )
