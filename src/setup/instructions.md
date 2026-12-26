## Memory

Use the memotide tools to remember things across sessions.

- At the start of a session, call `memory_context` without a query and describe the task in `context`.
- Before a decision that earlier work may have settled, search with `memory_recall`. Translate the question into keywords and add synonyms that the memory may use instead.
- To see what happened lately, search with `newest` and only the subject as keywords. For one fact, search without it. While a result says that more were left out, continue with `after` or say that the answer may be incomplete.
- When you learn something that will matter later, save it with `memory_store`. Write it in the language of the other memories, English by default. Choose a `kind`, describe the task in `context`, and list words that a later search may use instead in `cues`.
- When a memory turns out to be wrong or outdated, replace it with `memory_correct`.
- When a task is finished, use `memory_review` for a batch or two of memories that have no kind or `cues` yet.
