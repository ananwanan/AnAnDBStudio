//! Review-only CREATE TABLE previews backed by SHOW CREATE TABLE.

use anandb_core::DatabaseError;

use crate::schema::{identifier, qualified};

pub fn create_table_preview(
    target_namespace: &str,
    name: &str,
    catalog_definition: &str,
) -> Result<String, DatabaseError> {
    if catalog_definition.len() > (256 * 1024 - 1024).min(anandb_core::MAX_CELL_BYTES)
        || catalog_definition.contains('\0')
    {
        return Err(DatabaseError::limit(
            "MySQL table definition exceeds the preview limit",
        ));
    }
    let prefix = format!("CREATE TABLE {}", identifier(name)?);
    let definition = catalog_definition
        .strip_prefix(&prefix)
        .filter(|body| body.starts_with(" (\n"))
        .ok_or_else(|| DatabaseError::invalid("MySQL returned an unsupported CREATE TABLE form"))?;
    let upper = definition.to_ascii_uppercase();
    if !upper.contains("\n) ENGINE=INNODB")
        || [
            "FOREIGN KEY",
            "REFERENCES ",
            "PARTITION BY",
            "TABLESPACE",
            "DATA DIRECTORY",
            "INDEX DIRECTORY",
            "CONNECTION=",
            "SYSTEM VERSIONING",
        ]
        .iter()
        .any(|pattern| upper.contains(pattern))
    {
        return Err(DatabaseError::invalid(
            "Preview requires an ordinary InnoDB table without foreign keys or external storage options",
        ));
    }
    let target = qualified(target_namespace, name)?;
    let body = definition.trim_end().trim_end_matches(';');
    Ok(format!("CREATE TABLE {target}{body}\n;\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qualifies_only_the_table_header_and_escapes_database_and_table_names() {
        let original = "CREATE TABLE `a``b` (\n  `v` varchar(10) DEFAULT 'a`b'\n) ENGINE=InnoDB";
        let plan = create_table_preview("t`s", "a`b", original).unwrap();
        assert!(plan.starts_with("CREATE TABLE `t``s`.`a``b` (\n"));
        assert!(plan.contains("DEFAULT 'a`b'"));
    }

    #[test]
    fn rejects_noncanonical_ddl_and_untranslated_foreign_keys() {
        assert!(create_table_preview("t", "a", "CREATE TABLE a (x int)").is_err());
        assert!(create_table_preview("t", "a",
            "CREATE TABLE `a` (\n  FOREIGN KEY (`x`) REFERENCES `src`.`parent`(`id`)\n) ENGINE=InnoDB",
        ).is_err());
    }
}
