# Example: cross-project — source B

`B/target.kdl` is the node A references; `B/detail.kdl` is the `@sub`
target. B is an independent source: it indexes itself and publishes its
own outgoing/incoming relationships; nothing is merged into A's files.

## Generate (once the CLI is built)

```sh
# in this directory (B is its own source/root):
hsht init target.hsht --from target.kdl   # placeholder — CLI lands in M5
hsht init detail.hsht --from detail.kdl
hsht index build .
hsht graph incoming urn:hsht:01900000-0321-7000-8000-000000000321   # partial unless A is mounted+indexed
```

The incoming result is complete only for indexed sources; with A not
mounted it must be reported as partial (spec/HSHT-RESOLVER.md §4).
