# zksandbox — spec/

| File | Owns |
|---|---|
| [`zksandbox.md`](./zksandbox.md) | PRD + law: module boundary and boundary rejects, architecture, guest manifests, artifact format, receipts, canonical encodings and hash domain separation, hostcall ABI, determinism law, toolchain pipeline contract, language qualification framework, conformance, versioning & rotation |
| [`architecture.svg`](./architecture.svg) | the architecture diagram embedded by `zksandbox.md` §2 |
| [`WORK-ORDER.md`](./WORK-ORDER.md) | The build order: features F-00…F-10, verification tasks V-01…V-06, file structure, test minimums, deliverables, acceptance commands |
| [`task.naming.md`](./task.naming.md) | Normative task ID conventions: `F-<nn>` feature, `V-<nn>` verify, letter suffix = slice, task vs spec separation |
| [`language/js.md`](./language/js.md) | First language definition — closed grammar, laws, memory model, host surface, rule-cited rejects, limits, vectors, plus normative annexes A (numeric law), B (pinned algorithms), C (pinned tables) |

A **language** enters the module only through a language spec in `language/`
that proves determinism. A new language is a new file here — never an edit to
the architecture.

## Conventions

- **Task IDs.** `F-<nn>` = feature, `V-<nn>` = verify task, letter suffix = slice
  (`V-01a`); task briefs live in `tasks/<type>/` and are instructions only.
  See [`task.naming.md`](./task.naming.md).
- **Normative keywords.** MUST / MUST NOT / MAY carry their RFC 2119 meaning. A
  statement without a normative keyword is explanatory.
- **Closed whitelists.** Anything not enumerated does not exist, and "not listed" is
  itself a citeable reject rule (JS-B12 for the first language).
- **Every reject cites a rule ID and a location.** No uncited rejections, at any stage:
  `JS-Bn` (compile), `IO-Bn` (run boundary), `VR-Bn` (verify).
- **Every rule has a vector.** Adding a rule requires adding its reject vector in the
  same commit; adding a runtime error requires adding its `limits` vector in the same
  commit. A rule without a vector is not enforced.
- **Rules must be statically decidable.** A rule may not depend on a property that
  cannot be decided at compile time; where a property is undecidable, ban the whole
  category instead of the specific case.
- **No dangling references.** A spec may not reference a concept that lives outside
  `spec/` or that has been removed from it. Cross-file references are relative links.
- **Pinned means pinned.** Anything a determinism claim depends on — soft-float library,
  allocator, case-mapping tables, `ecma_edition`, `unicode_version`, front-end version —
  is pinned by hash or exact version in a manifest or lockfile, and changing it is a new
  image or a new `compiler_image`, never a rebuild.
