//! Review-only synchronization plans from bounded SQLite catalog snapshots.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use serde::Serialize;

use crate::browse::table::identifier;
use crate::schema::{SchemaObject, SchemaObjectKind, SchemaSnapshot};

const MAX_SQL: usize = 256 * 1024;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaSyncPreview {
    pub sql: String,
    pub needs_review: Vec<String>,
    pub destructive: bool,
    pub source_version: i64,
    pub target_version: i64,
}

fn internal(object: &SchemaObject) -> bool {
    object.name.to_ascii_lowercase().starts_with("sqlite_")
        || object
            .table_options
            .as_ref()
            .is_some_and(|table| table.table_type == "shadow")
}

fn comparison_key(object: &SchemaObject) -> (u8, String) {
    let kind = match object.kind {
        SchemaObjectKind::Table => 0,
        SchemaObjectKind::View => 1,
        SchemaObjectKind::Index => 2,
        SchemaObjectKind::Trigger => 3,
    };
    (kind, object.name.to_ascii_lowercase())
}

fn ordinary_table(object: &SchemaObject) -> bool {
    object
        .table_options
        .as_ref()
        .is_some_and(|table| table.table_type == "table")
}

fn equivalent(left: &SchemaObject, right: &SchemaObject) -> bool {
    left.ddl == right.ddl
        && left.columns == right.columns
        && left.table_options == right.table_options
        && left.foreign_keys == right.foreign_keys
        && left.index == right.index
        && left.table_name.eq_ignore_ascii_case(&right.table_name)
}

pub fn preview_schema_sync(
    source: &SchemaSnapshot,
    target: &SchemaSnapshot,
    include_index_removals: bool,
) -> Result<SchemaSyncPreview, &'static str> {
    let source_objects: HashMap<_, _> = source
        .objects
        .iter()
        .filter(|object| !internal(object))
        .map(|object| (comparison_key(object), object))
        .collect();
    let target_objects: HashMap<_, _> = target
        .objects
        .iter()
        .filter(|object| !internal(object))
        .map(|object| (comparison_key(object), object))
        .collect();

    let mut additions = Vec::new();
    let mut matching_tables = HashSet::new();
    let mut needs_review = Vec::new();
    for object in source.objects.iter().filter(|object| !internal(object)) {
        match target_objects.get(&comparison_key(object)) {
            Some(existing) if equivalent(object, existing) => {
                if object.kind == SchemaObjectKind::Table && ordinary_table(object) {
                    matching_tables.insert(object.name.to_ascii_lowercase());
                }
            }
            Some(_) => needs_review.push(format!(
                "Changed {:?} {:?}: review a manual migration",
                object.kind, object.name
            )),
            None => additions.push(object),
        }
    }
    let mut sql = String::new();
    let mut destructive = false;
    // Tables are created without copying rows. SQLite permits references to other
    // tables in the same batch, including cycles, when those tables exist by COMMIT.
    let mut new_tables: HashSet<_> = additions
        .iter()
        .filter(|object| {
            ordinary_table(object)
                && object.ddl.is_some()
                && !target_objects.contains_key(&(1, object.name.to_ascii_lowercase()))
                && !target_objects.contains_key(&(2, object.name.to_ascii_lowercase()))
        })
        .map(|object| object.name.to_ascii_lowercase())
        .collect();
    loop {
        let invalid: Vec<_> = additions
            .iter()
            .filter(|object| {
                new_tables.contains(&object.name.to_ascii_lowercase())
                    && object.kind == SchemaObjectKind::Table
                    && object.foreign_keys.iter().any(|foreign| {
                        let parent = foreign.target_table.to_ascii_lowercase();
                        !new_tables.contains(&parent) && !matching_tables.contains(&parent)
                    })
            })
            .map(|object| object.name.to_ascii_lowercase())
            .collect();
        if invalid.is_empty() {
            break;
        }
        for name in invalid {
            new_tables.remove(&name);
        }
    }

    for object in target.objects.iter().filter(|object| !internal(object)) {
        if source_objects.contains_key(&comparison_key(object)) {
            continue;
        }
        if include_index_removals
            && object.kind == SchemaObjectKind::Index
            && object.ddl.is_some()
            && matching_tables.contains(&object.table_name.to_ascii_lowercase())
        {
            let _ = writeln!(sql, "DROP INDEX main.{};", identifier(&object.name));
            destructive = true;
        } else {
            needs_review.push(format!(
                "Target-only {:?} {:?}: retained, requires manual review",
                object.kind, object.name
            ));
        }
    }

    // Views and triggers may reference arbitrary objects in their bodies. SQLite's
    // catalog cannot establish a complete dependency order for a portable plan.
    additions.sort_by_key(|object| comparison_key(object).0);
    for object in additions {
        let name = object.name.to_ascii_lowercase();
        let owner = object.table_name.to_ascii_lowercase();
        let can_create = match object.kind {
            SchemaObjectKind::Table => new_tables.contains(&name),
            SchemaObjectKind::Index => {
                (new_tables.contains(&owner) || matching_tables.contains(&owner))
                    && !target_objects.contains_key(&(0, name.clone()))
                    && !target_objects.contains_key(&(1, name))
            }
            SchemaObjectKind::View | SchemaObjectKind::Trigger => false,
        };
        if let Some(ddl) = object.ddl.as_ref().filter(|_| can_create) {
            if ddl.len() > MAX_SQL.saturating_sub(sql.len()) {
                return Err("Synchronization preview exceeds 256 KiB");
            }
            // A newline ensures an original trailing line comment cannot eat the terminator.
            let _ = writeln!(sql, "{}\n;", ddl.trim_end());
        } else {
            needs_review.push(format!(
                "Source-only {:?} {:?}: review definition and dependencies",
                object.kind, object.name
            ));
        }
    }
    if !sql.is_empty() {
        sql = format!("BEGIN IMMEDIATE;\n{sql}COMMIT;\n");
    }
    if sql.len() > MAX_SQL {
        return Err("Synchronization preview exceeds 256 KiB");
    }
    Ok(SchemaSyncPreview {
        sql,
        needs_review,
        destructive,
        source_version: source.schema_version,
        target_version: target.schema_version,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::read_main_schema;
    use rusqlite::Connection;

    #[test]
    fn previews_new_objects_and_explicit_index_removals_without_writing() {
        let mut source = Connection::open_in_memory().unwrap();
        let mut target = Connection::open_in_memory().unwrap();
        let common = "CREATE TABLE parent(id INTEGER PRIMARY KEY);";
        source.execute_batch(common).unwrap();
        target.execute_batch(common).unwrap();
        source
            .execute_batch(
                r#"
            CREATE TABLE "child""猫" (id INTEGER REFERENCES parent(id));
            CREATE INDEX by_parent ON "child""猫"(id);
            CREATE VIEW child_view AS SELECT * FROM "child""猫";
        "#,
            )
            .unwrap();
        target
            .execute_batch(r#"CREATE INDEX "old""index" ON parent(id);"#)
            .unwrap();
        let source = read_main_schema(&mut source).unwrap();
        let before = read_main_schema(&mut target).unwrap();
        let safe = preview_schema_sync(&source, &before, false).unwrap();
        assert!(!safe.destructive && !safe.sql.contains("DROP"));
        assert!(safe.sql.starts_with("BEGIN IMMEDIATE;"));
        assert!(safe.sql.ends_with("COMMIT;\n"));
        assert!(
            safe.needs_review
                .iter()
                .any(|note| note.contains("child_view"))
        );
        let staged = preview_schema_sync(&source, &before, true).unwrap();
        assert!(staged.destructive && staged.sql.contains(r#"DROP INDEX main."old""index";"#));
        assert_eq!(read_main_schema(&mut target).unwrap(), before);
        target.execute_batch(&staged.sql).unwrap();
        let after = read_main_schema(&mut target).unwrap();
        assert!(
            after
                .objects
                .iter()
                .any(|object| object.name == "child\"猫")
        );
        assert!(
            !after
                .objects
                .iter()
                .any(|object| object.name == "old\"index")
        );
    }

    #[test]
    fn withholds_changed_tables_and_missing_dependency_chains() {
        let mut source = Connection::open_in_memory().unwrap();
        let mut target = Connection::open_in_memory().unwrap();
        source
            .execute_batch(
                "CREATE TABLE p(id INTEGER PRIMARY KEY); CREATE TABLE c(id REFERENCES p);
                              CREATE TABLE g(id REFERENCES c);",
            )
            .unwrap();
        target.execute_batch("CREATE TABLE p(value TEXT);").unwrap();
        let preview = preview_schema_sync(
            &read_main_schema(&mut source).unwrap(),
            &read_main_schema(&mut target).unwrap(),
            false,
        )
        .unwrap();
        assert!(preview.sql.is_empty());
        assert_eq!(preview.needs_review.len(), 3);
    }
}
