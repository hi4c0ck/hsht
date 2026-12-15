# GraphRAG Zero vs. HSHT — positioning review

English review note (the wiki is otherwise mixed RU/EN). **Not normative** — it lives in
`10-roadmap/` because it motivates a candidate deferred feature: a semantic retrieval layer.
Reviewed against Microsoft Research's public description of GraphRAG Zero (Nov 2026) and the
HSHT v0.2.0 codebase (format 1.0 frozen).

## 1. What GraphRAG Zero is (facts)

Fourth generation of Microsoft's GraphRAG line:

1. **Original GraphRAG** (Apr 2024): LLM extracts entities/relationships, summarizes communities
   (local + global search). Valuable analytic artifacts, expensive LLM index.
2. **Fast indexing**: concept-co-occurrence graph with conventional NLP, community reports from
   source text. Cheaper, still pre-computes summaries.
3. **LazyGraphRAG**: defers all generative work to query time; lightweight graph organizes data.
   Indexing cost measured at ~0.1% of full GraphRAG.
4. **GraphRAG Zero** (Nov 2026): graph **derived from embedding geometry**. No LLM calls at
   index time; a real-time configuration also has no generative calls at query time — the model
   writes only the final answer. Context assembly measured at **0.93 s average** (includes query
   embedding, excludes answer generation; research setup, not service latency).

Key property: retrieval spends its budget on **representative** evidence — coverage of relevant
topical clusters, not just the most-similar chunks. Measured: global answer assertion coverage
53.4% (vector RAG) → 57.4% (GraphRAG Zero) at a 50-chunk budget, same embedding model and answer
generator, 200 synthetic questions over podcasts + news. The 4-point gain is workload-specific
(one corpus, one budget, one model — treat it as directional).

Honest caveats, some from Microsoft's own write-up:

- GraphRAG Zero has **higher cluster recall but lower chunk precision** than plain vector RAG —
  breadth and precision are different strengths, and the system trades between them.
- No human-readable entity/relationship descriptions — the original GraphRAG's analytic artifacts
  are explicitly lost (the "Zero" is: no LLM anywhere in the retrieval path, by design).
- Proprietary: shipped inside Foundry IQ (Azure AI Search) and GitHub **Repo Mind Light**; the
  implementation is not open source.
- Evaluation lineage: **BenchmarkQED** — AutoQ activity-based query synthesis, LLM-judged
  assertion support (full = 1 / partial = 0.5 / absent = 0), and retrieval metrics whose recall
  unit is *relevant topical clusters*, not documents.

## 2. Where each one sits in the stack

- **GraphRAG Zero = a retrieval algorithm.** A statistical graph over chunks of unstructured
  text, keyed by embedding geometry. It answers questions; it does not define what a "node" is.
- **HSHT = substrate + engine.** An authored document format (typed parallel edges, frozen byte
  layout) plus deterministic navigation (URN/CAS resolution, CSR traversal, federation, agent
  interface). It defines what a node is; it answers structural questions.

Shared philosophy: graph-structured, *connected* context beats top-k similarity for agents.
And a converged property: **cheap index with no model at index time**. For the GraphRAG line this
was the generational leap (vs. the original's LLM index); for HSHT it is a day-one property —
deterministic CSR build (~1.9 s at 100k nodes / 1M edges, release, measured) with BLAKE3-keyed
reconciliation, no model anywhere.

## 3. Comparison (symmetric, no house-washing)

| | GraphRAG Zero | HSHT |
|---|---|---|
| Stack layer | retrieval algorithm (query-side) | document format + navigation engine |
| Graph origin | **derived** from embedding co-occurrence | **authored** in KDL: `@sub` / `@ref` / `@pipe`, typed, parallel edges |
| Node identity | none — vectors and chunk hashes | UUIDv7 + BLAKE3 CAS content identity, frozen 96-byte prefix |
| Integrity | none (quality only: assertion coverage, cluster recall) | CRC32C on header/body, byte-identical round-trips, golden fixtures |
| Query semantics | semantic: local–global spectrum, representative evidence | structural: URN/CAS traversal, depth/limit, `complete=false` until all mounts scanned |
| Models required | embedding model mandatory; generative model only for the final answer | none — fully deterministic |
| Human-editable evidence | no (readable entity/relationship descriptions explicitly lost) | yes — KDL body, lossless edit, unknown content preserved |
| Cross-source | single corpus in the model; multi-source only in deployments (Repo Mind Light pairs it with live code retrieval) | first-class: mounts, URN/CAS federation, no file merging |
| Determinism | statistical (embedding model version, ANN approximation, cluster drift on re-index) | same corpus + same query ⇒ same evidence set (static engine; the *learned* layer of §6 is statistical by design — §7) |
| Agent interface | Repo Mind Light container / Foundry IQ | `hsht-mcp` (STDIO JSON-RPC), `hsht_resolve` … `hsht_validate` |
| Evaluation | BenchmarkQED (answer + retrieval quality metrics) | byte-level format pinning only; no retrieval-quality metrics yet |
| Deployment | proprietary service | open, MIT, local-first |

## 4. What GraphRAG Zero does that HSHT does not (the honest gap)

1. **Semantic/global questions.** "What are the recurring risks across this corpus?" — HSHT
   today cannot answer any question of this class. It has no similarity, no topics, no themes:
   navigation is structural only.
2. **Representative budget allocation.** GZ spreads its retrieval budget across topical clusters;
   HSHT traversal is depth/limit-based — structurally faithful but topically blind. A depth-3
   traversal of a hub can return 100 nodes from one topic and zero from another.
3. **Quality metrics for retrieved context.** BenchmarkQED's assertion coverage / cluster recall
   measure whether the context a system feeds a model is *good*. HSHT has no analogue yet: our
   tests pin bytes, not usefulness.

## 5. What HSHT does that GraphRAG Zero explicitly gives up

1. **Readable, authored entities and relationships** — GZ Zero's documented loss.
2. **Stable identity across re-indexing.** GZ's graph nodes are emergent from embeddings: re-embed
   with a new model and the graph can shift. HSHT node identity is UUIDv7 in the body; content
   identity is BLAKE3. Re-indexing never moves an identity.
3. **Integrity semantics.** CRC32C + golden round-trips; GZ has none.
4. **Parallel-edge fidelity.** HSHT forbids deduplication by (source, target) because two
   relationships between the same nodes with different `select`/`event` parameters carry
   different meaning. A co-occurrence graph is a weighted bag; it has no such edges.
5. **Cross-project federation without merging files.**
6. **Determinism.** GZ's statistical layer inside our deterministic substrate is exactly where
   the design has to be careful (see §6.7).

## 6. Porting the GraphRAG Zero lesson: a semantic layer on an HSHT graph

GZ is proprietary, so we cannot depend on it. The port is its *idea*: representative, model-free
retrieval at interactive latency — built on HSHT primitives instead of chunk embeddings-as-graph.
Concrete sketch (no format 1.0 change required):

> **Audited in §7 (2026-12-15):** this sketch assumes infrastructure that does not yet exist
> (generation retention, a profile crate, tiered evaluation signals) and its scoring formula
> is depth-biased. Read §7 before implementing anything from this section.

1. **Payload rides in `extensions`.** The KDL core already defines `extensions { vendor.* { … } }`
   namespaces: uninterpreted by Core, preserved on every lossless edit, no format bump. A semantic
   payload (`description`/`summary` fields, an `embedding_model` pin) lives there; documents that
   have no semantic payload simply don't participate in the index.
2. **Vectors keyed by NodeId, not chunk hash.** A new crate (`hsht-semantic`, or a feature of
   `hsht-index`) embeds a node's text payload (meta name/type + layers + semantic extension) with a
   pinned model and stores vectors under the node's UUIDv7. This is the structural difference from
   GZ: our vectors are a *cache over identities*, the way CSR is a cache over documents —
   delete-and-rebuild safe.
3. **Re-embedding piggybacks on existing reconciliation.** The catalog already stores
   `content_fingerprint` (BLAKE3-256 of the body) per node; `IndexStatus.changed[]` tells us
   exactly which bodies were edited. Re-embed only changed nodes; vectors are just another derived
   snapshot under `.hsht-cache/` (atomic write, same `complete=false` contract as reverse
   navigation: a stale vector index must be surfaced as partial, not presented as full).
4. **Authored graph stays authoritative; retrieval borrows GZ's trick.** Query → ANN top-k over
   node vectors → **budget allocation across layers**. HSHT `layers` are already human-curated
   topical groupings — the authored analogue of the "topical clusters" GZ has to discover
   statistically. Concretely: top-k hits spread over layers L1…L3 ⇒ sample members per layer ⇒
   a representative evidence set, no LLM in the path. This is GZ's representative-evidence result
   with the discovery step replaced by authorship.
5. **Interfaces.** New CLI `hsht search "<query>" --root .` mirroring `hsht graph traverse`;
   new MCP tool `hsht_search` next to `hsht_traverse` / `hsht_find_references`. The agent then
   has both paths — deterministic structural (URN/traverse) and statistical semantic (search) —
   the same split Repo Mind Light ships (authored repo relations + retrieval over issues/PRs).
6. **Evaluation, BenchmarkQED-style.** Golden semantic corpus (a new `fixtures/semantic/` plus
   `examples/`), hand-curated assertions ("the answer must mention node Y's role in layer L"),
   LLM-judged assertion coverage + cluster recall measured over layers. This would be HSHT's
   first retrieval-quality metric, alongside the byte-level format pinning that stays untouched.
7. **Costs, stated plainly.** A dependency on an embedding model (pin the model id, store it in
   the cache; BLAKE3 identity remains the source of truth — vectors are never authoritative).
   Query latency is embedding-dominated (GZ-class ~1 s for context assembly; our CSR expansion
   adds ~1 ms at 100k scale). A statistical layer in a deterministic system: model version and
   index staleness must be first-class fields in `hsht_search` results, not footnotes.

## 7. Audited verdict (2026-12-15)

This section supersedes the first-pass verdict. It was produced by auditing the §6 sketch
against the codebase (`crates/hsht-graph`, `crates/hsht-index`), the normative spec
(`spec/`, `schemas/core/`) and the wiki — three independent passes. Claims that survived
all three are marked verified; the rest were downgraded. The numeric example is
recomputed (an earlier draft's weights summed to 1.15, not 1.0 — caught in pass 3).

### 7.1 Blockers — §6 as written is not buildable yet

1. **Generation retention does not exist.** The cold path publishes a new weight generation
   while agents are mid-route; that needs multi-generation snapshot retention for active
   readers. Verified absent three ways: the word `generation` occurs in exactly one test file
   across all crates; `Index` holds exactly `{catalog, graph, cache_dir}`
   (`crates/hsht-index/src/lib.rs`), with no version fields; `wiki/04-engine/lazy-indexing.md`
   lists the absence explicitly as a 0.1.x limitation.
2. **Extension semantics belong to profiles, not core — and no profile crate exists.**
   `schemas/core/HSHT-CORE-SCHEMA.md` (§ extensions): *"Core validation MUST NOT reject,
   reinterpret, or drop unknown extension content"*; `spec/HSHT-COMPATIBILITY.md` §2: unknown
   content under `extensions` is *preserve; ignoring for core semantics is always allowed*
   (the default), and §6 defers the mandatory-extension registry beyond v0.1.0. The word
   "extension" does not occur in `hsht-core` at all. Seed weights / expectation tables
   therefore require a profile crate (generation profiles are deferred) — §6 assumed it
   without saying so.
3. **Reward provenance — the self-confirmation loop.** The cold path learns from evaluation
   signal E. If E is produced by the same agent that chose the path, learning reinforces the
   agent's habits, not result quality. E must be tiered: user-explicit > outcome-based (the
   picked asset was actually used downstream) > agent-acceptance (weak signal; learning rate
   scaled down). This is the design's load-bearing assumption and the first decision to pin.
4. **The routing score is depth-biased and degenerates at the top.** `score = prior × sim`
   decays exponentially with path depth (a 5-hop path ~ sim⁵ vs 1-hop sim), biasing
   cross-depth comparison toward shallow nodes; and subtree digests of siblings near a root
   all resemble the parent's topic, so `sim` discriminates weakest at the first, most
   consequential hops. Repairs: per-depth beam comparison or geometric-mean path scoring;
   discriminative relevance `sim(c) − mean(sim(siblings))`.

### 7.2 Significant gaps (decisions needed; none architectural blockers)

- **Determinism does not transfer.** `DeltaGraph` guarantees snapshot+delta ≡ rebuild for
  *structure* (ordering rules + the `delta_matches_rebuild_property` test in
  `crates/hsht-graph/src/lib.rs`), but weight learning is order-dependent. Deterministic
  replay requires logical sequence numbers on events (event sourcing) — a real repair,
  absent from §6.
- **`sat` vs `complete` are orthogonal.** `TraversalResult { complete, truncated }` covers
  coverage (whole vs subset). Convergence (learned vs not) is a second axis; and with
  forgetting (λ>0) weights never converge — they occupy a fluctuation band, so the
  saturation criterion must match that semantics.
- **Federation is undefined for weights.** Mounts live in the *root's* cache
  (`<root>/.hsht-cache/mounts.json` — read by `hsht-cli` and `hsht-mcp`); a route crossing
  into a mounted source finds no local weight table. Per-source vs root-side sidecars must
  be decided.
- **JSON snapshots inherit the known scale wall.** `hsht-index` persists `catalog.json` /
  `graph.json` via `write_atomic` (temp file + rename); the SQLite/packed-CSR migration is
  deferred. A per-child weight table exceeds the catalog in size.
- **Sidecar integrity.** Documents are BLAKE3/CRC32C-protected; `weights.json` /
  `digests.json` would have no checksums — a tampered sidecar silently steers routing.
  Project-idiomatic repair: per-file `cas:blake3:<hex>` manifest.
- **Alias matching is a small engine, not a keyword check** (token boundaries — "prod" ⊂
  "product"; multilingual aliases; drift). **No-match behavior** (all sims ≈ 0) had no stop
  criterion in §6. **Digest CAS keys** need canonical child ordering (mirroring the catalog's
  ordinal determinism), and first-build cost is O(N × embedding calls).

### 7.3 What held up under audit (verified)

- **NodeId keying (UUIDv7) survives renames/moves.** Reconciliation diffs by
  `content_fingerprint` + `id` (`crates/hsht-index/src/lib.rs`); a renamed file keeps its
  UUID and links (wiki §06). A sidecar keyed by NodeId inherits this — a real advantage
  over path- or chunk-keyed designs.
- **Wipe-cache → static floor.** `hsht-index` is explicit: *"the on-disk layout is a cache,
  never a source of truth"* (lib.rs doc comment). A deletable learned layer keeps the
  static model authoritative; learning regresses to seeds on rebuild.
- **Local-only normalization is sound in principle** (per-node tables, no global field);
  the `DeltaGraph` upsert/tombstone/compact shape is a real template (subject to §7.2's
  determinism caveat); hot-path reads are deterministic given a fixed generation.
- **Digest CAS-incrementality** reuses the existing `content_fingerprint` methodology
  (BLAKE3-256 of the body) — the shape is right; the canonicalization work of §7.2 remains.

### 7.4 Format impact: none. Everything else is overlay.

The `.hsht` format (1.0, frozen) needs **zero changes** for the whole design:

| Layer | Content | Format change? |
|---|---|---|
| Container layout (96-byte prefix), KDL core (`meta`/`layers`/`relationships`/`assets`), UUIDv7, BLAKE3 CAS, CRC32C, relationship kinds | untouched | **No** |
| `extensions` node (0..1) | already exists in format 1.0; authors *may* attach seed weights, expectation tables, semantic payload (vendor namespace) | No — use of an existing rule; lossless preservation is already the spec default |
| A future normative semantic profile | a spec release "on top of format 1.0" (as generation profiles are) | No — profile, not a format bump |

Everything else is **overlay**, each piece independently optional and deletable:

- `.hsht-cache/pwe/` — digests, weights, event queue (derived cache, regenerable)
- a learned-weights crate + a profile crate defining the extensions semantics
- CLI `hsht route` / MCP `hsht_route`; the workspace plugin as event source
- embedding-model pinning (inside the sidecar), evaluation fixtures, BenchmarkQED-style harness
- index generation retention (shared roadmap item, §7.1.1)

**Minimal variant:** nothing is written into documents at all — uniform seed (1/n),
query-side multiplier heuristics, digests/weights/events entirely in the sidecar. Authored
seeds in `extensions` are an enhancement for authors who want to steer, not a requirement.

### 7.5 Verdict

**The concept is sound; the §6 formalization, as written, is not buildable.** It assumes
missing infrastructure (generation retention, a profile crate) and an unverified reward
signal, and its scoring formula is depth-biased. Rating: the concept as-is 7/10; after the
§7.1 repairs, ~8.5/10 — with residual risk operational (E quality, alias maintenance), not
architectural.

Worked example, recomputed (weights now sum to 1.0): node A (asset root) with
`W = {sketches:.15, refs:.45, production:.35, unsorted:.05}` and digest similarities
`{sketches:.45, refs:.70, production:.80, unsorted:.20}` → scores
`{.0675, .315, .280, .010}`: refs win a neutral query on the learned prior even though
production matches semantically better; the same query with an explicit "prod" multiplier
(×2.0) scores production `.560` and wins. Global normalization never appears — each node's
table is locally normalized only.

On "can we beat GraphRAG Zero": it is the wrong frame across layers, but on the overlap —
*semantic questions over HSHT documents* — the audited advantages hold (no identity drift,
authored edges, integrity, federation), and on raw text GZ wins by existing; that is not a
game HSHT plays. The territory GZ does not contest at all is *routing*: leading an agent
through an authored graph with learned per-node policies. That is the pee-embedding
design's actual claim.

**Settled (stable, safe to build plugins against):** format 1.0 frozen and untouched by
this design (§7.4); the static model is the authoritative floor and the learned layer is
an optional, deletable overlay. **Open by design (not blockers for plugin work):** the four §7.1 decisions — E tiering (first to pin: it decides whether the learned layer ever
learns something real), profile ownership, generation retention, scoring repair.

**Correction (same day, pre-implementation of stage 1.5):** the
local-normalization semantics credited in §7.3 ("sound in principle") was
superseded by the project owner's design review: per-edge **independent
trust masses** with a saturating Möbius squash (`p = m/(1+m)`, precomputed
at publish), no sibling normalization (fat nodes are meaningful), additive
tiered pours, and pairwise-tournament margin/uncertainty flags. The
first compare-bench collapse was an artifact of the sum-to-1 semantics;
under corrected semantics in-distribution routing fully recovers while
OOD remains bound by root-hop relevance contrast (measured). See
`wiki/06-indexing/pee-embedding.md` and the addendum in
`benchmarks/results-routing-compare-0.2.0.md`.
