use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use rusqlite::backup::{Backup, StepResult};
use rusqlite::{Connection, OptionalExtension};

use super::sql::{Tokens, qualify_definition, references_name, rename_table_definition};
use super::{
    ChangeResult, SchemaChangePlan, SchemaObject, SchemaObjectKind, SchemaSnapshot, error,
    identifier,
};

pub(super) enum TableDefinitionEdit<'a> {
    Reorder(&'a [String]),
    Definition(&'a str),
    ChangeType {
        column: &'a str,
        sql_type: &'static str,
    },
}

pub(super) struct RebuildPlan {
    pub table: String,
    pub temporary: String,
    pub comparison: Option<String>,
    pub auto_increment: bool,
}

fn text_literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

pub(super) fn plan(
    snapshot: &SchemaSnapshot,
    table: &SchemaObject,
    edit: TableDefinitionEdit<'_>,
    plan: &mut SchemaChangePlan,
) -> ChangeResult<RebuildPlan> {
    let Some(ddl) = &table.ddl else {
        return Err("SQLite does not provide the original table definition".into());
    };
    if table.columns.len() > 256 {
        return Err("The table rebuild designer supports at most 256 columns".into());
    }
    if snapshot.objects.iter().any(|object| {
        object
            .foreign_keys
            .iter()
            .any(|key| key.target_table.eq_ignore_ascii_case(&table.name))
    }) {
        return Err("Rebuild requires no incoming or self-referencing foreign keys. Review the dependent tables first.".into());
    }

    let mut indexes = Vec::new();
    let mut triggers = Vec::new();
    for object in &snapshot.objects {
        let Some(definition) = &object.ddl else {
            continue;
        };
        let owned = object.table_name.eq_ignore_ascii_case(&table.name);
        match (object.kind, owned) {
            (SchemaObjectKind::Index, true) => {
                indexes.push(qualify_definition(object.kind, &object.name, definition)?)
            }
            (SchemaObjectKind::Trigger, true) => {
                if trigger_body_depends(definition, &table.name)? {
                    return Err(format!(
                        "Trigger {:?} references the table from its body. Its row ordering or write semantics must be reviewed before rebuilding.",
                        object.name
                    ));
                }
                triggers.push(qualify_definition(object.kind, &object.name, definition)?);
            }
            (SchemaObjectKind::View | SchemaObjectKind::Trigger, false)
                if references_name(definition, &table.name) =>
            {
                return Err(format!(
                    "Object {:?} may depend on this table. Review it before rebuilding.",
                    object.name
                ));
            }
            _ => {}
        }
    }

    let temporary = (0..=snapshot.objects.len())
        .map(|serial| format!("__anandb_rebuild_{serial}"))
        .find(|candidate| {
            !snapshot
                .objects
                .iter()
                .any(|object| object.name.eq_ignore_ascii_case(candidate))
        })
        .ok_or("Could not allocate a SQLite rebuild table name")?;
    let name = &table.name;
    let source = format!("main.{}", identifier(name));
    let destination = format!("main.{}", identifier(&temporary));
    let compare_values = !matches!(edit, TableDefinitionEdit::Reorder(_));
    let (create, after) = if let TableDefinitionEdit::Definition(new_ddl) = edit {
        let after = qualify_definition(SchemaObjectKind::Table, name, new_ddl)?;
        let create = rename_table_definition(new_ddl, name, &temporary)?;
        validate_replacement(snapshot, table, &after)?;
        (create, after)
    } else {
        let body = rearrange_definition(ddl, table, edit)?;
        (
            format!("CREATE TABLE {destination} {body}"),
            format!("CREATE TABLE {source} {body}"),
        )
    };
    let comparison = compare_values.then(|| {
        table
            .columns
            .iter()
            .filter(|field| {
                // Generated values may intentionally change as part of an explicit DDL edit.
                field.hidden == 0
            })
            .flat_map(|field| {
                let name = identifier(&field.name);
                [format!("{name} COLLATE BINARY"), format!("typeof({name})")]
            })
            .collect::<Vec<_>>()
            .join(", ")
    });
    if create.len() > crate::schema::MAX_METADATA_TEXT_BYTES
        || after.len() > crate::schema::MAX_METADATA_TEXT_BYTES
    {
        return Err("Rebuilt table definition exceeds the schema metadata size limit".into());
    }
    plan.definition_before = Some(ddl.clone());
    plan.definition_after = Some(after);
    let mut mapping = table
        .columns
        .iter()
        .filter(|column| column.hidden == 0)
        .map(|column| identifier(&column.name))
        .collect::<Vec<_>>();
    if !table
        .table_options
        .as_ref()
        .is_some_and(|options| options.without_rowid)
        && !integer_primary_key(snapshot, table)
    {
        let alias = ["rowid", "_rowid_", "oid"]
            .into_iter()
            .find(|alias| {
                table
                    .columns
                    .iter()
                    .all(|column| !column.name.eq_ignore_ascii_case(alias))
            })
            .ok_or(
                "The implicit rowid is hidden by declared column names and cannot be preserved",
            )?;
        mapping.insert(0, identifier(alias));
    }
    let mapping = mapping.join(", ");
    plan.sql.push(create);
    plan.sql.push(format!(
        "INSERT OR ABORT INTO {destination} ({mapping}) SELECT {mapping} FROM {source};"
    ));
    let auto_increment = table
        .columns
        .iter()
        .any(|column| column.auto_increment == Some(true));
    if auto_increment {
        let original = text_literal(name);
        let target = text_literal(&temporary);
        plan.sql.push(format!("UPDATE main.sqlite_sequence SET seq = max(seq, (SELECT seq FROM main.sqlite_sequence WHERE name = {original})) WHERE name = {target} AND EXISTS (SELECT 1 FROM main.sqlite_sequence WHERE name = {original});"));
        plan.sql.push(format!("INSERT INTO main.sqlite_sequence (name, seq) SELECT {target}, seq FROM main.sqlite_sequence WHERE name = {original} AND NOT EXISTS (SELECT 1 FROM main.sqlite_sequence WHERE name = {target});"));
    }
    plan.sql.push(format!("DROP TABLE {source};"));
    plan.sql.push(format!(
        "ALTER TABLE {destination} RENAME TO {};",
        identifier(name)
    ));
    plan.sql.extend(indexes);
    plan.sql.extend(triggers);
    plan.requires_backup = true;
    plan.warnings.push("SQLite will rebuild the table in one transaction. A consistent backup is required. Table data and stored constraints will be checked before commit.".into());
    Ok(RebuildPlan {
        table: name.clone(),
        temporary,
        comparison,
        auto_increment,
    })
}

fn rearrange_definition(
    ddl: &str,
    table: &SchemaObject,
    edit: TableDefinitionEdit<'_>,
) -> ChangeResult<String> {
    let (mut columns, constraints, tail) = table_definition(ddl, table)?;

    let ordered_names = match edit {
        TableDefinitionEdit::Definition(_) => return Err("Expected a structured field edit".into()),
        TableDefinitionEdit::Reorder(names) => {
            if names.len() != columns.len()
                || names
                    .iter()
                    .map(|name| name.to_ascii_lowercase())
                    .collect::<HashSet<_>>()
                    .len()
                    != columns.len()
                || names
                    .iter()
                    .any(|name| !columns.contains_key(&name.to_ascii_lowercase()))
            {
                return Err(
                    "The new field order must contain each original column exactly once".into(),
                );
            }
            if names
                .iter()
                .zip(&table.columns)
                .all(|(name, column)| name.eq_ignore_ascii_case(&column.name))
            {
                return Err("The field order has not changed".into());
            }
            names
                .iter()
                .map(|name| name.to_ascii_lowercase())
                .collect::<Vec<_>>()
        }
        TableDefinitionEdit::ChangeType { column, sql_type } => {
            let field = table
                .columns
                .iter()
                .find(|field| field.name.eq_ignore_ascii_case(column))
                .ok_or_else(|| format!("Unknown column {column:?}"))?;
            if field.primary_key_position > 0 || field.hidden != 0 {
                return Err(
                    "A primary key or generated column cannot change type through this rebuild"
                        .into(),
                );
            }
            if table
                .table_options
                .as_ref()
                .is_some_and(|options| options.strict)
                && sql_type == "NUMERIC"
            {
                return Err("STRICT tables do not support the NUMERIC declaration".into());
            }
            if field.declared_type.eq_ignore_ascii_case(sql_type) {
                return Err("The field type has not changed".into());
            }
            let definition = columns
                .get_mut(&field.name.to_ascii_lowercase())
                .ok_or("The column definition did not match SQLite metadata")?;
            *definition = replace_type(definition, sql_type)?;
            table
                .columns
                .iter()
                .map(|field| field.name.to_ascii_lowercase())
                .collect()
        }
    };

    let mut definitions = ordered_names
        .iter()
        .map(|name| columns[name].as_str())
        .collect::<Vec<_>>();
    definitions.extend(constraints.iter().map(String::as_str));
    Ok(format!("(\n{}\n){tail}", definitions.join("\n, ")))
}

fn validate_replacement(
    snapshot: &SchemaSnapshot,
    original: &SchemaObject,
    ddl: &str,
) -> ChangeResult<()> {
    let scratch = Connection::open_in_memory().map_err(error)?;
    super::execute_one(&scratch, ddl)?;
    let parsed = crate::schema::read_schema_snapshot(&scratch).map_err(error)?;
    let replacement = super::table(&parsed, &original.name)?;
    if original.columns.len() != replacement.columns.len()
        || original.columns.iter().any(|column| {
            !replacement.columns.iter().any(|new| {
                column.name.eq_ignore_ascii_case(&new.name)
                    && (column.hidden == 0) == (new.hidden == 0)
            })
        })
    {
        return Err("A replacement must map every column by name and preserve which columns store user data. Use the separate add, remove and rename actions for column mappings.".into());
    }
    if original
        .table_options
        .as_ref()
        .map(|options| options.without_rowid)
        != replacement
            .table_options
            .as_ref()
            .map(|options| options.without_rowid)
        || integer_primary_key(snapshot, original) != integer_primary_key(&parsed, replacement)
    {
        return Err(
            "The new definition changes the rowid model and cannot preserve all row identities"
                .into(),
        );
    }
    let rowid_column = |table: &SchemaObject| {
        table
            .columns
            .iter()
            .find(|column| column.primary_key_position == 1)
            .map(|column| column.name.to_ascii_lowercase())
    };
    if integer_primary_key(snapshot, original)
        && rowid_column(original) != rowid_column(replacement)
    {
        return Err(
            "A replacement cannot move the INTEGER PRIMARY KEY row identity to a different column"
                .into(),
        );
    }
    let auto_increment = |table: &SchemaObject| {
        table
            .columns
            .iter()
            .any(|column| column.auto_increment == Some(true))
    };
    if auto_increment(original) != auto_increment(replacement) {
        return Err("A replacement must preserve the table's AUTOINCREMENT state".into());
    }
    if replacement
        .foreign_keys
        .iter()
        .any(|key| key.target_table.eq_ignore_ascii_case(&original.name))
    {
        return Err("Rebuild does not support a new self-referencing foreign key".into());
    }
    Ok(())
}

fn integer_primary_key(snapshot: &SchemaSnapshot, table: &SchemaObject) -> bool {
    table.columns.iter().any(|column| {
        column.primary_key_position == 1 && column.declared_type.eq_ignore_ascii_case("INTEGER")
    }) && !snapshot.objects.iter().any(|object| {
        object.table_name.eq_ignore_ascii_case(&table.name)
            && object
                .index
                .as_ref()
                .is_some_and(|index| index.origin == "pk")
    })
}

fn trigger_body_depends(ddl: &str, name: &str) -> ChangeResult<bool> {
    let mut tokens = Tokens::new(ddl);
    while let Some(token) = tokens.next()? {
        if token.is("BEGIN") {
            return Ok(references_name(&ddl[token.end..], name));
        }
    }
    Err("Could not identify the trigger body".into())
}

type DefinitionParts<'a> = (HashMap<String, String>, Vec<String>, &'a str);

fn table_definition<'a>(ddl: &'a str, table: &SchemaObject) -> ChangeResult<DefinitionParts<'a>> {
    let mut tokens = Tokens::new(ddl);
    if !tokens.required()?.is("CREATE") || !tokens.required()?.is("TABLE") {
        return Err("The original SQLite table definition could not be reconstructed".into());
    }
    let name = tokens.required()?;
    let open = tokens.required()?;
    if !name.identifier().eq_ignore_ascii_case(&table.name) || !open.is("(") {
        return Err("The original SQLite table definition did not match table metadata".into());
    }
    let mut fragments = Vec::new();
    let mut depth = 1;
    let mut start = open.end;
    let end = loop {
        let token = tokens.required()?;
        match token.text {
            "(" => depth += 1,
            ")" => {
                depth -= 1;
                if depth == 0 {
                    fragments.push(ddl[start..token.start].trim().to_owned());
                    break token.end;
                }
            }
            "," if depth == 1 => {
                fragments.push(ddl[start..token.start].trim().to_owned());
                start = token.end;
            }
            _ => {}
        }
    };
    let mut columns = HashMap::new();
    let mut constraints = Vec::new();
    for fragment in fragments {
        let token = Tokens::new(&fragment).required()?;
        if ["CONSTRAINT", "PRIMARY", "FOREIGN", "UNIQUE", "CHECK"]
            .iter()
            .any(|word| token.is(word))
        {
            constraints.push(fragment);
        } else if columns
            .insert(token.identifier().to_ascii_lowercase(), fragment)
            .is_some()
        {
            return Err("The original SQLite table definition repeated a column".into());
        }
    }
    if columns.len() != table.columns.len()
        || table.columns.iter().any(|column| {
            column.hidden == 1 || !columns.contains_key(&column.name.to_ascii_lowercase())
        })
    {
        return Err("The original SQLite table has clauses the designer cannot map safely".into());
    }
    Ok((columns, constraints, &ddl[end..]))
}

fn replace_type(definition: &str, sql_type: &str) -> ChangeResult<String> {
    let mut tokens = Tokens::new(definition);
    let name = tokens.required()?;
    let mut depth = 0;
    while let Some(token) = tokens.next()? {
        if token.is("(") {
            depth += 1;
        } else if token.is(")") {
            depth -= 1;
        } else if depth == 0
            && [
                "CONSTRAINT",
                "PRIMARY",
                "NOT",
                "NULL",
                "UNIQUE",
                "CHECK",
                "DEFAULT",
                "COLLATE",
                "REFERENCES",
                "GENERATED",
                "AS",
            ]
            .iter()
            .any(|word| token.is(word))
        {
            return Ok(format!(
                "{} {sql_type} {}",
                &definition[..name.end],
                &definition[token.start..]
            ));
        }
    }
    Ok(format!("{} {sql_type}", &definition[..name.end]))
}

pub(super) fn backup_database(
    connection: &Connection,
    target: &Path,
    migration: &super::SchemaMigration<'_>,
    progress: impl Fn(u32, u32),
) -> ChangeResult<()> {
    if target.exists() {
        return Err("Backup file already exists. Choose a new filename.".into());
    }
    let parent = target
        .parent()
        .ok_or("Backup requires a local destination file")?;
    let file = tempfile::NamedTempFile::new_in(parent).map_err(error)?;
    {
        let mut destination = Connection::open(file.path()).map_err(error)?;
        destination
            .progress_handler(1000, Some(migration.interrupt()))
            .map_err(error)?;
        {
            let backup = Backup::new(connection, &mut destination).map_err(error)?;
            loop {
                migration.check()?;
                let result = backup.step(128).map_err(error)?;
                let pages = backup.progress();
                let total = pages.pagecount.max(0) as u32;
                let remaining = pages.remaining.max(0) as u32;
                progress(total.saturating_sub(remaining), total);
                match result {
                    StepResult::Done => break,
                    StepResult::Busy | StepResult::Locked => {
                        std::thread::sleep(Duration::from_millis(20))
                    }
                    _ => {}
                }
            }
        }
        let result = destination.query_row("PRAGMA main.quick_check(1)", [], |row| {
            row.get::<_, String>(0)
        });
        migration.check()?;
        let result = result.map_err(error)?;
        if result != "ok" {
            return Err("The SQLite backup did not pass quick_check".into());
        }
    }
    migration.check()?;
    file.as_file().sync_all().map_err(error)?;
    file.persist_noclobber(target).map_err(error)?;
    Ok(())
}

impl RebuildPlan {
    pub(super) fn verify_before(&self, connection: &Connection) -> ChangeResult<i64> {
        let mut statement = connection.prepare("SELECT sql FROM temp.sqlite_schema WHERE type IN ('view', 'trigger') AND sql IS NOT NULL").map_err(error)?;
        let mut rows = statement.query([]).map_err(error)?;
        while let Some(row) = rows.next().map_err(error)? {
            let ddl: String = row.get(0).map_err(error)?;
            if references_name(&ddl, &self.table) {
                return Err("A temporary view or trigger may depend on the table".into());
            }
        }
        if self.auto_increment {
            let result: Option<(i64, String)> = connection.query_row(
                "SELECT count(*), coalesce(min(typeof(seq)), 'integer') FROM main.sqlite_sequence WHERE name = ?1",
                [&self.table],
                |row| Ok((row.get(0)?, row.get(1)?)),
            ).optional().map_err(error)?;
            if result.is_some_and(|(count, kind)| count > 1 || kind != "integer") {
                return Err("SQLite AUTOINCREMENT state is ambiguous or is not an integer".into());
            }
        }
        connection
            .query_row(
                &format!("SELECT count(*) FROM main.{}", identifier(&self.table)),
                [],
                |row| row.get(0),
            )
            .map_err(error)
    }

    pub(super) fn verify_copy(
        &self,
        connection: &Connection,
        expected: i64,
        inserted: usize,
    ) -> ChangeResult<()> {
        if i64::try_from(inserted).ok() != Some(expected) {
            return Err("Rebuilt table row count did not match the source".into());
        }
        if let Some(fields) = &self.comparison {
            let source = format!("SELECT {fields} FROM main.{}", identifier(&self.table));
            let destination = format!("SELECT {fields} FROM main.{}", identifier(&self.temporary));
            let changed: bool = connection.query_row(
                &format!("SELECT EXISTS({source} EXCEPT {destination}) OR EXISTS({destination} EXCEPT {source})"),
                [], |row| row.get(0),
            ).map_err(error)?;
            if changed {
                return Err(
                    "The new declaration would change stored values or storage classes".into(),
                );
            }
        }
        Ok(())
    }

    pub(super) fn verify_after(&self, connection: &Connection) -> ChangeResult<()> {
        let check: String = connection
            .query_row(
                &format!("PRAGMA main.integrity_check({})", text_literal(&self.table)),
                [],
                |row| row.get(0),
            )
            .map_err(error)?;
        if check != "ok" {
            return Err("Rebuilt table did not pass SQLite integrity_check".into());
        }
        let violation = connection
            .query_row(
                &format!(
                    "PRAGMA main.foreign_key_check({})",
                    text_literal(&self.table)
                ),
                [],
                |_| Ok(()),
            )
            .optional()
            .map_err(error)?;
        if violation.is_some() {
            return Err("Rebuilt table did not pass SQLite foreign_key_check".into());
        }
        Ok(())
    }
}
