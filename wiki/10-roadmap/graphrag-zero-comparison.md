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
| Determinism | statistical (embedding model version, ANN approximation, cluster drift on re-index) | same corpus + same query ⇒ same evidence set |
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

## 7. Verdict

- **Not competitors: different stack layers.** GZ Zero ≈ statistical retrieval over chunks;
  HSHT ≈ authored graph + deterministic navigation. Neither subsumes the other.
- **GZ's lesson for HSHT:** without a semantic layer, HSHT can only answer structural questions.
  The theme/global question class is the system's blind spot, and it has no retrieval-quality
  metrics either.
- **HSHT's counter-offer to the GZ model:** everything GZ Zero deliberately gives up — readable
  entities, stable identity, integrity, parallel edges, cross-source federation — is HSHT's
  core. A GZ-style representative retrieval **on an authored graph** (vector cache over NodeIds +
  layer-based budget allocation, both riding existing reconciliation) gets the breadth result
  without the drift; that sketch is §6, and it needs no change to the frozen format 1.0.
- **Honest HSHT weaknesses this comparison highlights:** no P95 statistics yet (single-run
  benches), superlinear CSR build at 1M scale (201 s, known debt), JSON snapshots pending the
  SQLite/packed-CSR migration, no semantic capability anywhere in the roadmap — §6 is the
  candidate item to add.
