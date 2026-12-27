"""Measures how well and how fast MCP memory servers find the evidence for a question.

Every server gets the same memories and the same questions over MCP, with its default settings.
"""

import argparse
import hashlib
import itertools
import json
import os
import pathlib
import re
import statistics
import subprocess
import tempfile
import time

LIMIT = 10
ADVERSARIAL = 5
CHARACTERS_PER_TOKEN = 4


class Server:
    """An MCP server that runs as a child process."""

    def __init__(self, command, env):
        pipes = {"stdin": subprocess.PIPE, "stdout": subprocess.PIPE, "stderr": subprocess.DEVNULL}
        self.process = subprocess.Popen(command, env=os.environ | env, text=True, **pipes)
        self.requests = 0
        client = {"name": "benchmark", "version": "1"}
        self.ask("initialize", protocolVersion="2025-06-18", capabilities={}, clientInfo=client)
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def send(self, message):
        self.process.stdin.write(json.dumps(message) + "\n")
        self.process.stdin.flush()

    def ask(self, method, **params):
        self.requests += 1
        self.send({"jsonrpc": "2.0", "id": self.requests, "method": method, "params": params})
        for line in self.process.stdout:
            reply = json.loads(line) if line.startswith("{") else {}
            if reply.get("id") == self.requests:
                return reply["result"]
        raise RuntimeError("the server stopped")

    def call(self, tool, **arguments):
        result = self.ask("tools/call", name=tool, arguments=arguments)
        text = "\n".join(block.get("text", "") for block in result["content"])
        if result.get("isError"):
            raise RuntimeError(text[:500])
        return text

    def memory(self):
        """Megabytes of the process and its children, with shared pages counted once."""
        family, found = [self.process.pid], []
        while family:
            pid = family.pop()
            found.append(pid)
            children = pathlib.Path(f"/proc/{pid}/task/{pid}/children").read_text()
            family.extend(map(int, children.split()))
        sizes = [pathlib.Path(f"/proc/{pid}/smaps_rollup").read_text() for pid in found]
        return sum(int(re.search(r"^Pss:\s+(\d+)", size, re.M)[1]) for size in sizes) / 1024

    def close(self):
        self.process.stdin.close()
        self.process.terminate()
        self.process.wait()


class Memotide:
    def command(self, folder):
        return [arguments.memotide, "--db", f"{folder}/memory.sqlite", "mcp"], {}

    def store(self, server, key, text):
        self.save(server, key, text)

    def save(self, server, key, text, **extra):
        reply = server.call("memory_store", text=text, source={"uri": f"locomo://{key}"}, **extra)
        self.keys = getattr(self, "keys", {}) | {json.loads(reply)["id"]: key}

    def search(self, server, question):
        reply = server.call("memory_recall", query=question, limit=LIMIT)
        return reply, [self.keys[found] for found in re.findall(r"^\[([0-9a-f]{8}) ", reply, re.M)]


class Cued(Memotide):
    """Stores each memory with words that a model chose for later searches."""

    def store(self, server, key, text):
        self.cues = getattr(self, "cues", None) or json.loads(pathlib.Path(arguments.cues).read_text())
        cues = self.cues[key_of(text)]
        extra = {"cues": cues} if cues else {}
        self.save(server, key, text, **extra)


class Mnemosy(Memotide):
    """Uses its embedding and reranking models if they are in its cache, and only words otherwise."""

    def command(self, folder):
        scope = ["--workspace", "benchmark", "--agent", "benchmark"]
        return [*arguments.mnemosy.split(), "mcp", "--db", f"{folder}/memory.sqlite", *scope], {}

    def search(self, server, question):
        reply = server.call("memory_recall", query=question, limit=LIMIT)
        return reply, [self.keys[row["memory"]["id"]] for row in json.loads(reply)]


class Reference:
    def command(self, folder):
        return arguments.reference.split(), {"MEMORY_FILE_PATH": f"{folder}/memory.jsonl"}

    def store(self, server, key, text):
        entity = {"name": key, "entityType": "memory", "observations": [text]}
        server.call("create_entities", entities=[entity])

    def search(self, server, question):
        reply = server.call("search_nodes", query=question, limit=LIMIT)
        return reply, [entity["name"] for entity in json.loads(reply)["entities"]]


class MemoryService:
    """Uses the package with its embedding model, `mcp-memory-service[sqlite]`."""

    def command(self, folder):
        return [arguments.memory_service, "server"], {
            "MCP_MEMORY_SQLITE_PATH": f"{folder}/memory.db",
            "MCP_MEMORY_STORAGE_BACKEND": "sqlite_vec",
            # It would refuse turns that resemble an earlier one, and so lose evidence.
            "MCP_SEMANTIC_DEDUP_ENABLED": "false",
        }

    def store(self, server, key, text):
        reply = server.call("memory_store", content=text)
        self.keys = getattr(self, "keys", {}) | {re.search(r"hash: (\w+)", reply)[1]: key}

    def search(self, server, question):
        reply = server.call("memory_search", query=question, limit=LIMIT)
        return reply, [self.keys[found] for found in re.findall(r"Hash: (\w+)", reply)]


class BasicMemory:
    """Storing takes more than a second per note, so all but a few are written as files and indexed."""

    SAMPLE = 10

    def command(self, folder):
        self.folder, self.project = pathlib.Path(folder), pathlib.Path(folder).name.lower()
        self.run("project", "add", self.project, folder)
        return [arguments.basic_memory, "mcp"], {}

    def run(self, *command):
        subprocess.run([arguments.basic_memory, *command], check=True, capture_output=True)

    def prepare(self, turns):
        """Indexes everything, and returns what is left to store one by one."""
        keys = list(turns)
        (self.folder / "turns").mkdir()
        for key in keys[self.SAMPLE :]:
            title = key.replace(":", "-")
            (self.folder / f"turns/{title}.md").write_text(f"---\ntitle: {title}\n---\n\n{turns[key]}\n")
        self.run("reindex", "--project", self.project)
        return {key: turns[key] for key in keys[: self.SAMPLE]}

    def store(self, server, key, text):
        title = key.replace(":", "-")
        server.call("bm_write", content=text, title=title, directory="turns", project=self.project)

    def search(self, server, question):
        reply = server.call("bm_search", query=question, page_size=LIMIT, project=self.project)
        found = re.findall(r"turns/d(\d+)-(\d+)", reply, re.I)
        return reply, list(dict.fromkeys(f"D{session}:{turn}" for session, turn in found))


SERVERS = {
    "memotide": Memotide,
    "memotide-cues": Cued,
    "mnemosy": Mnemosy,
    "server-memory": Reference,
    "mcp-memory-service": MemoryService,
    "basic-memory": BasicMemory,
}


def conversations(path):
    """The turns of each conversation, and the questions whose evidence is among them."""
    for sample in json.loads(pathlib.Path(path).read_text()):
        talk, turns = sample["conversation"], {}
        sessions = [name for name in talk if re.fullmatch(r"session_\d+", name)]
        for session in sessions:
            date = talk[f"{session}_date_time"]
            turns |= {turn["dia_id"]: f"{turn['speaker']}, {date}: {turn['text']}" for turn in talk[session]}
        questions = [
            (question["question"], set(question["evidence"]))
            for question in sample["qa"]
            if question["category"] != ADVERSARIAL and question.get("evidence")
        ]
        yield turns, [(text, evidence) for text, evidence in questions if evidence <= turns.keys()]


def key_of(text):
    """Stands for a text of the dataset, which is not copied here."""
    return hashlib.sha256(text.encode()).hexdigest()[:16]


def forms(questions):
    """The questions as they are, and as keywords that an agent chose without seeing the memories."""
    keywords = json.loads(pathlib.Path(arguments.keywords).read_text())
    return {
        "question": questions,
        "keywords": [(keywords[key_of(question)], evidence) for question, evidence in questions],
    }


def look_up(adapter, server, query, evidence):
    started = time.perf_counter()
    reply, found = adapter.search(server, query)
    elapsed = (time.perf_counter() - started) * 1000
    share = len(evidence & set(found[:LIMIT])) / len(evidence)
    return share, elapsed, len(reply) / CHARACTERS_PER_TOKEN, len(found)


def measure(adapter, turns, questions, folder):
    command, env = adapter.command(folder)
    if hasattr(adapter, "prepare"):
        turns = adapter.prepare(turns)
    server = Server(command, env)
    started = time.perf_counter()
    for key, text in turns.items():
        adapter.store(server, key, text)
    storing = (time.perf_counter() - started) / len(turns) * 1000
    adapter.search(server, "warm up")
    results = {
        form: [look_up(adapter, server, query, evidence) for query, evidence in queries]
        for form, queries in forms(questions).items()
    }
    memory = server.memory()
    server.close()
    return results, storing, memory


def summarize(name, form, results, storing, memory):
    shares, times, tokens, counts = zip(*results)
    return {
        "server": name,
        "query": form,
        "questions": len(results),
        "recall": round(statistics.mean(shares) * 100, 1),
        "hit": round(statistics.mean(share > 0 for share in shares) * 100, 1),
        "searchMs": round(statistics.median(times), 1),
        "searchMsP95": round(statistics.quantiles(times, n=20)[-1], 1),
        "storeMs": round(statistics.mean(storing), 1),
        "tokens": round(statistics.mean(tokens)),
        "results": round(statistics.mean(counts), 1),
        "memoryMb": round(max(memory)),
    }


def report(name):
    outcomes = []
    last = arguments.skip + arguments.conversations
    for turns, questions in itertools.islice(conversations(arguments.data), arguments.skip, last):
        with tempfile.TemporaryDirectory() as folder:
            outcomes.append(measure(SERVERS[name](), turns, questions, folder))
    results, storing, memory = zip(*outcomes)
    for form in results[0]:
        joined = [line for result in results for line in result[form]]
        yield summarize(name, form, joined, storing, memory)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("servers", nargs="+", choices=SERVERS)
    parser.add_argument("--data", default="locomo10.json")
    parser.add_argument("--keywords", default=str(pathlib.Path(__file__).with_name("keywords.json")))
    parser.add_argument("--cues", default=str(pathlib.Path(__file__).with_name("cues.json")))
    parser.add_argument("--skip", type=int, default=0, help="conversations to leave out at the start")
    parser.add_argument("--conversations", type=int, default=3)
    parser.add_argument("--memotide", default="memotide")
    parser.add_argument("--mnemosy", default="mnemosy")
    parser.add_argument("--reference", default="mcp-server-memory")
    parser.add_argument("--memory-service", default="memory")
    parser.add_argument("--basic-memory", default="basic-memory")
    arguments = parser.parse_args()
    for chosen in arguments.servers:
        for line in report(chosen):
            print(json.dumps(line), flush=True)
