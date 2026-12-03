use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use anandb_extensions::{
    Capability, DriverRegistry, EXTENSION_API_VERSION, Engine, Manifest, Permission, RegistryError,
    Version, VersionReq,
};

use crate::error::{AppError, AppErrorCode};

static DRIVERS: OnceLock<Result<DriverRegistry<Engine>, RegistryError>> = OnceLock::new();

pub(crate) fn resolve(engine: Engine, capability: Capability) -> Result<Engine, AppError> {
    let registry = DRIVERS
        .get_or_init(builtin_drivers)
        .as_ref()
        .map_err(|error| AppError::new(AppErrorCode::Internal, error.to_string()))?;
    Ok(*registry
        .resolve(engine, capability)
        .map_err(|error| AppError::new(AppErrorCode::InvalidArgument, error.to_string()))?
        .implementation)
}

fn builtin_drivers() -> Result<DriverRegistry<Engine>, RegistryError> {
    let app_version = Version::parse(env!("CARGO_PKG_VERSION"))
        .map_err(|_| RegistryError::IncompatibleVersion)?;
    let supported_app = VersionReq::parse(&format!("={app_version}"))
        .map_err(|_| RegistryError::IncompatibleVersion)?;
    let mut registry = DriverRegistry::new(app_version.clone());
    for (engine, id) in [
        (Engine::Sqlite, "anandb.sqlite"),
        (Engine::PostgreSql, "anandb.postgresql"),
        (Engine::MySql, "anandb.mysql"),
        (Engine::MariaDb, "anandb.mariadb"),
    ] {
        let mut capabilities =
            BTreeSet::from([Capability::Connect, Capability::Query, Capability::Browse]);
        let mut requested_permissions =
            BTreeSet::from([Permission::ReadMetadata, Permission::ExecuteUserSql]);
        if engine != Engine::PostgreSql {
            capabilities.extend([Capability::EditRows, Capability::DesignSchema]);
            requested_permissions.extend([Permission::EditRows, Permission::ModifySchema]);
        }
        if engine == Engine::Sqlite {
            requested_permissions.insert(Permission::OpenSelectedDatabase);
        } else {
            capabilities.insert(Capability::SshTunnel);
            requested_permissions.extend([
                Permission::ConnectToDatabaseEndpoint,
                Permission::ForwardDatabaseEndpoint,
            ]);
        }
        registry.register(
            Manifest {
                id: id.into(),
                version: app_version.clone(),
                api_version: EXTENSION_API_VERSION,
                compatible_app: supported_app.clone(),
                engine,
                capabilities,
                permissions: requested_permissions,
                settings: BTreeMap::new(),
            },
            engine,
            builtin_permission_policy(engine),
        )?;
        registry.activate(engine, &BTreeMap::new())?;
    }
    Ok(registry)
}

fn builtin_permission_policy(engine: Engine) -> BTreeSet<Permission> {
    match engine {
        Engine::Sqlite => [
            Permission::OpenSelectedDatabase,
            Permission::ReadMetadata,
            Permission::ExecuteUserSql,
            Permission::EditRows,
            Permission::ModifySchema,
        ]
        .into(),
        Engine::PostgreSql => [
            Permission::ConnectToDatabaseEndpoint,
            Permission::ReadMetadata,
            Permission::ExecuteUserSql,
            Permission::ForwardDatabaseEndpoint,
        ]
        .into(),
        Engine::MySql | Engine::MariaDb => [
            Permission::ConnectToDatabaseEndpoint,
            Permission::ReadMetadata,
            Permission::ExecuteUserSql,
            Permission::ForwardDatabaseEndpoint,
            Permission::EditRows,
            Permission::ModifySchema,
        ]
        .into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grants_mutation_dispatch_for_drivers_that_support_it() {
        assert!(resolve(Engine::MySql, Capability::EditRows).is_ok());
        assert!(resolve(Engine::MariaDb, Capability::DesignSchema).is_ok());
        assert!(resolve(Engine::PostgreSql, Capability::EditRows).is_err());
    }

    #[test]
    fn registers_all_engines_and_only_remote_engines_allow_tunnels() {
        let registry = builtin_drivers().unwrap();
        assert_eq!(registry.manifests().count(), 4);
        assert!(matches!(
            registry.resolve(Engine::Sqlite, Capability::SshTunnel),
            Err(RegistryError::UnsupportedCapability)
        ));
        for engine in [Engine::PostgreSql, Engine::MySql, Engine::MariaDb] {
            assert_eq!(resolve(engine, Capability::SshTunnel).unwrap(), engine);
        }
    }
}
