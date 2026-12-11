# Example: cross-project

Two independent sources, `A/` and `B/`, joined only logically:
A references B's nodes by `urn:hsht:<uuid>` (spec/HSHT-FEDERATION.md).
No file is copied or merged between them.

- `A/README.md` — A side: mount B, resolve/traverse across the boundary.
- `B/README.md` — B side: build B's own `.hsht` files and its local index.

Each `.kdl` file is a document **body**; the `hsht` CLI (M5 placeholder
commands in the per-source READMEs) wraps it into a `.hsht` container.
