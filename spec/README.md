# clawish/zkvm — spec/

Normative specifications for the provable execution stack. This folder is the
**executable source of truth**: the vectors in `vectors/` and the compiler in
`compiler/` enforce what these documents define.

| File | Owns |
|---|---|
| [`zkvm.md`](./zkvm.md) | Provable execution architecture — engine layer, guest images, receipts, determinism law, versioning & rotation |
| [`language/js.md`](./language/js.md) | The JS language definition for provable execution — grammar whitelist, determinism laws, JS-specific vectors |

## Subset-framework rule

A **language** enters the engine layer only through a language spec in this
folder that proves determinism (grammar whitelist + laws + vectors). The
framework lives in `zkvm.md` §5; a new language is a new file here —
never an edit to the architecture.

## Spec vs docs

- `spec/` = normative, versioned, enforced (a spec edit is a protocol event)
- `docs/` = user-facing, descriptive (follows the code)
