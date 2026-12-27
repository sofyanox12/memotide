"""Lets a model write the cues of memories, as memotide asks agents to do when they store one.

The model sees a part of the conversation, but not the questions.
"""

import itertools

import generate
import run

BATCH = 60
TASK = """Each line below is a memory that an assistant is about to store. For each one, list 6 to 10 words that are NOT in it but that someone might use later when searching for it: synonyms, the general category, the activity or topic, and what a question about it would say. Use the surrounding lines for context. Leave the list empty for greetings and small talk."""


if __name__ == "__main__":
    parser = generate.options(__doc__, "cues.json")
    parser.add_argument("--skip", type=int, default=0)
    parser.add_argument("--conversations", type=int, default=1)
    arguments = parser.parse_args()
    last = arguments.skip + arguments.conversations
    chosen = itertools.islice(run.conversations(arguments.data), arguments.skip, last)
    groups = [list(turns.values()) for turns, _ in chosen]
    generate.fill(
        arguments.output, run.key_of, groups, BATCH, lambda lines: generate.answers(arguments.model, TASK, lines)
    )
