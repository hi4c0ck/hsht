# Example: nested

A three-node `@sub` chain spread over three separate documents
(`root` → `child` → `grandchild`), plus a `@ref` back-edge.
`@sub` is structural in v0.1.0 — no physical nesting of files is required
(spec/HSHT-RELATIONSHIPS.md §4).

## Generate (once the CLI is built)

```sh
hsht init root.hsht       --from root.kdl        # placeholder — CLI lands in M5
hsht init child.hsht      --from child.kdl
hsht init grandchild.hsht --from grandchild.kdl
hsht index build .
hsht graph traverse urn:hsht:01900000-0211-7000-8000-000000000211 --relations sub,ref --depth 4 --limit 500
hsht graph incoming urn:hsht:01900000-0212-7000-8000-000000000212
```

All three `.kdl` files are bodies only; each becomes one `.hsht` container.
