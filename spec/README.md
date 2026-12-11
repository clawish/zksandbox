# zksandbox — spec/

| File | Owns |
|---|---|
| [`zksandbox.md`](./zksandbox.md) | PRD + law: module boundary, proof backends, guest images, receipts, determinism, toolchain, language framework, versioning & rotation |
| [`WORK-ORDER.md`](./WORK-ORDER.md) | The build order: features, file structure, test minimums, deliverables, acceptance commands |
| [`language/js.md`](./language/js.md) | First language definition — grammar, laws, rejects, vectors |

A **language** enters the module only through a language spec in `language/`
that proves determinism. A new language is a new file here — never an edit to
the architecture.
