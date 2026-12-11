# clawish/zkvm — spec/

Normative specifications for the provable execution stack. The vectors in
`vectors/` and the compiler in `compiler/` enforce what these documents define.

| File | Owns |
|---|---|
| [`zkvm.md`](./zkvm.md) | Provable execution architecture — engine layer, guest images, receipts, determinism law, versioning & rotation |
| [`language/js.md`](./language/js.md) | The JS language definition for provable execution — grammar, determinism laws, JS-specific vectors |

A **language** enters the engine layer only through a language spec in this
folder that proves determinism. A new language is a new file here — never an
edit to the architecture.
