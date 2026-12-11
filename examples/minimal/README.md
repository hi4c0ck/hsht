# Example: minimal

One node, `meta` only — the smallest valid Core document
(see `../../fixtures/valid/minimal.kdl` for the same shape as a fixture).

## Generate the `.hsht` file (once the CLI is built)

```sh
hsht init node.hsht --from node.kdl   # placeholder — CLI lands in M5
# or, equivalently once available:
hsht validate node.hsht
hsht inspect node.hsht
hsht export node.hsht                 # prints this KDL body back
```

`node.kdl` here is the **body** only; the `.hsht` container adds the
64-byte header + 32-byte preview prefix (spec/HSHT-CONTAINER.md).
Do not hand-edit a generated `.hsht` file's prefix — edit the body via the
CLI/library so header fingerprints and CRCs are regenerated atomically.
