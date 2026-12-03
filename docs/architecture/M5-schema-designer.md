# M5 Schema Designer architecture

## Implemented metadata slice (verification pending)

The existing `ConnectionWorker::schema` path invokes `SqliteDatabase::read_schema`. The driver reads the main schema under a DEFERRED transaction, retaining the signed SQLite schema cookie and original `sqlite_schema.sql` for each object. Table metadata uses parameterized table-valued PRAGMAs: table_xinfo, table_list, foreign_key_list, index_list and index_xinfo. Index origin distinguishes primary-key and unique-constraint indexes from explicitly created indexes; ordered foreign-key rows preserve composite constraints. Expression and rowid index terms are represented by SQLite's negative column IDs, not invented column names.

Limits remain 2,048 objects, 2,048 columns per object, 16,384 total columns, 64 KiB per text field and 4 MiB total text. Foreign-key rows, indexes and index terms share an additional 16,384-entry budget. Metadata over the limit is rejected rather than truncated.

The existing IPC v1 command returns additive fields. Older payloads remain readable; absent metadata is not equivalent to an empty relation list. Explorer displays original SQL, table options, foreign keys and index terms as text, without evaluating SQL.

## Safety boundaries

Raw DDL is retained rather than parsed into an incomplete editable model. The review flag is conservative for every object with DDL. CHECK, generated expressions, column collations not exposed by indexes, named constraints, deferrability, AUTOINCREMENT and trigger/view dependencies still need lossless parsing or explicit migration refusal. The schema cookie is not a secure fingerprint or a monotonic revision. Migration authorization must also verify expected object DDL and dependencies under the write lock.

## Planned (not implemented)

The Table Designer will hold a separate draft and a structured change set, using driver-generated SQL. A migration plan must include risk, object identity, expected source snapshot, mapping and dependency handling. The worker will serialize migration with editing and querying; read-only and open manual transactions are rejected. Unsupported constructs fail closed. SQLite table rebuild, backup, sequence restoration, cancellation, validation and draft invalidation are not implemented by this metadata change.
