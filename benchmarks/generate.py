"""Lets a model write what an agent would, and saves every answer so that a stopped run can go on."""

import argparse
import concurrent.futures
import json
import pathlib
import subprocess

WORKERS = 3


def options(description, output):
    parser = argparse.ArgumentParser(description=description)
    parser.add_argument("--data", default="locomo10.json")
    parser.add_argument("--memotide", default="memotide")
    parser.add_argument("--model", default="haiku")
    parser.add_argument("--output", default=output)
    return parser


def answers(model, task, lines):
    """One text per line, which stays empty if the model leaves the line out."""
    numbered = "\n".join(f"{index}. {line}" for index, line in enumerate(lines))
    prompt = f"{task}\nReply only with a JSON object that maps each number, as a string, to a string.\n\n{numbered}"
    command = ["claude", "-p", "--model", model, "--tools", "", "--strict-mcp-config"]
    reply = subprocess.run(command, input=prompt, capture_output=True, text=True, check=True).stdout
    found = json.loads(reply[reply.index("{") : reply.rindex("}") + 1])
    return [found.get(str(index), "").strip() for index in range(len(lines))]


def fill(output, key_of, groups, batch, answer):
    """Adds an answer for every line that has none. Lines of different groups are not mixed."""
    output = pathlib.Path(output)
    done = json.loads(output.read_text()) if output.exists() else {}
    batches = []
    for lines in groups:
        lines = [line for line in lines if key_of(line) not in done]
        batches += [lines[start : start + batch] for start in range(0, len(lines), batch)]
    with concurrent.futures.ThreadPoolExecutor(WORKERS) as pool:
        jobs = {pool.submit(answer, lines): lines for lines in batches}
        for job in concurrent.futures.as_completed(jobs):
            done |= zip(map(key_of, jobs[job]), job.result())
            output.write_text(json.dumps(done, indent=0, ensure_ascii=False, sort_keys=True) + "\n")
