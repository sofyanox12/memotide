# Benchmarks

`run.py` compares memotide with other MCP memory servers that run locally and need no API key. Each server gets the same memories and questions over MCP, and the script measures whether the evidence for a question is among the first ten results and how long the search takes.

## Results

Measured on 2026-12-26 with memotide 0.2.0 on an AMD Ryzen 5 7430U under Linux, with 3 conversations and 382 questions.

| Server | Evidence found, keywords | Evidence found, question | Search | Memory | Tokens per search |
|---|---|---|---|---|---|
| memotide 0.2.0 | 62.9% | 56.8% | 0.9 ms | 6 MB | 362 |
| mcp-memory-service 14.1.0 | 58.0% | 46.9% | 33 ms | 306 MB | 874 |
| basic-memory 1.1.0 | 70.3% | 63.6% | 106 ms | 546 MB | 626 |

basic-memory found the most evidence, and memotide was the fastest and used the least memory. The two others search with an embedding model, which takes most of their time and memory.

All servers were limited to four of twelve threads. Without the limit, basic-memory took 49 ms in one conversation and mcp-memory-service 32 ms in all ten.

Over all ten conversations with 1,527 questions, memotide found 61.8% with keywords and 54.7% with the question itself. mcp-memory-service found 44.1% with the question. The other combinations were not run at that size.

The reference server, `@modelcontextprotocol/server-memory` 2.2.4, took 1.7 ms and 126 MB. It looks for the whole query as one phrase, so neither form of the questions found anything. It is made to be searched with a single name or word, and its share says little next to the others.

## Method

The data is [LoCoMo](https://github.com/snap-research/locomo), long conversations with questions that name the turns holding the answer. Every turn is stored as one memory. Questions that have no answer or no usable evidence are left out. No model judges the results.

- **Evidence found** is the share of the named turns among the first ten results, averaged over the questions.
- **Search** is the median time of a call, seen from the client.
- **Memory** is the proportional set size of the server and its children after the searches.
- **Tokens** are estimated as a quarter of the characters in the reply.

An agent does not have to pass on a question as it is. memotide asks for keywords with synonyms, so a small model turned each question into keywords once, without seeing the memories. All servers were measured with these as well, and all found more with them.

Settings are the defaults, with two exceptions that help the other servers. mcp-memory-service is installed with its embedding model as its documentation recommends, and does not refuse memories that resemble others. basic-memory gets most notes as files that it then indexes, since storing them one by one takes about half a second each.

## Limits

LoCoMo consists of casual conversations in English. Memories that agents write are shorter and more to the point, so the numbers show how the servers compare and not what to expect in daily use. The servers also differ in what they offer beyond search.

## Repeat it

```bash
curl -LO https://raw.githubusercontent.com/snap-research/locomo/main/data/locomo10.json
uv tool install "mcp-memory-service[sqlite]==14.1.0"
uv tool install basic-memory==1.1.0
python3 benchmarks/run.py memotide mcp-memory-service basic-memory --conversations 3
```

The first start of the other two servers downloads their models. basic-memory adds a project per conversation to its configuration, so use a separate `HOME` if you work with it. The keywords are in `keywords.json`, and `keywords.py` creates them again.
