# Project context

Capsule builds a JSON object with the question, selected facts, recent log lines and excerpts of relevant files. It labels both source and log evidence as untrusted. A string in a README or stack trace cannot add message roles, grant access, or authorize a patch. A model may still follow misleading instructions. Review its evidence and every proposed change.

## Selection

Capsule looks for explicit file names and stack locations, matches question and log keywords, and ranks manifests, configuration and common entry points. Imports in highly ranked sources promote likely neighbours. This lexical index does not resolve every language's module aliases. Excerpts preserve line numbers. Lockfiles contribute their relative path and byte length only.

The scanner accepts a bounded set of source and configuration formats. It considers at most 4,096 candidates, 24 MiB of text and 128 KiB per text file. It skips non-UTF-8 and binary input, links, common output trees, environment files, private credential paths, data directories, database files and volume directories. Unix also excludes hard-linked files. Use a smaller project or select a specific subdirectory when the relevant files lie outside those bounds.

Place a `.capsuleignore` file in the project or a subdirectory to exclude more content. Both `.gitignore` and `.capsuleignore` use Git-style globs. A denial in either remains effective across the two rule sets. Negation within a rule set cannot reopen a pruned directory or override built-in exclusions. Ignore files must be ordinary UTF-8 files of at most 64 KiB. No global, parent or user ignore rules are loaded.

```gitignore
internal/
**/client-config.ts
private-assets/
```

Ignore rules apply to excerpt collection. They do not remove names or facts already produced by deterministic analysis, diagnostics or log lines. Review the context before sharing.

## Budget and cache

The JSON envelope, escaping and all field values count toward the estimated budget. Capsule uses three UTF-8 bytes per estimated token. This estimate is independent of provider billing and model-specific tokenization. A request can contain up to 128 recent log lines and twelve files. A file can contribute up to forty numbered lines. Longer content may be abbreviated.

The local AI index contains file-content digests and compact keyword and import bit sets. Each collection checks the current files, paths and ignore rules again. A content change rebuilds that file's record. A missing or malformed index is rebuilt. The index stores neither source text nor questions, logs or credentials. Fingerprints can still reveal whether known material is present, so protect the application data directory. This index is distinct from the [GitHub snapshot cache](cache.md).
