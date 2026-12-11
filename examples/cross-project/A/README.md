# Example: cross-project — source A

`A/root.kdl` declares a `@ref` to a node that lives in source B
(`urn:hsht:01900000-0321-7000-8000-000000000321`) and a `@sub` to another
B node. A contains **no copy** of B's files and no mount path — only URNs
(spec/HSHT-FEDERATION.md §5).

## Generate (once the CLI is built)

```sh
# in this directory (A is its own source/root):
hsht init root.hsht --from root.kdl      # placeholder — CLI lands in M5
hsht mount add project-b ../B
hsht index build .
hsht resolve urn:hsht:01900000-0321-7000-8000-000000000321
hsht graph traverse urn:hsht:01900000-0311-7000-8000-000000000311 --depth 4 --limit 500
```

Expected (conceptually): traversal crosses from A into B's local index and
continues there; removing the mount makes the B nodes `UNAVAILABLE`, not
invalid — A's document is unchanged.
