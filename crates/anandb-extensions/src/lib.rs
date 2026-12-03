//! Registry for drivers linked into AnAnDB Studio.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

pub use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};

pub const EXTENSION_API_VERSION: u16 = 1;

const MAX_SETTINGS: usize = 32;
const MAX_CHOICES: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    Sqlite,
    PostgreSql,
    MySql,
    MariaDb,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    Connect,
    Browse,
    Query,
    EditRows,
    DesignSchema,
    SshTunnel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    OpenSelectedDatabase,
    ConnectToDatabaseEndpoint,
    ReadMetadata,
    ExecuteUserSql,
    EditRows,
    ModifySchema,
    ForwardDatabaseEndpoint,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum SettingValue {
    Bool(bool),
    Choice(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Setting {
    Bool {
        default: bool,
    },
    Choice {
        default: String,
        values: BTreeSet<String>,
    },
}

pub type ExtensionConfig = BTreeMap<String, SettingValue>;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub id: String,
    pub version: Version,
    pub api_version: u16,
    pub compatible_app: VersionReq,
    pub engine: Engine,
    pub capabilities: BTreeSet<Capability>,
    pub permissions: BTreeSet<Permission>,
    pub settings: BTreeMap<String, Setting>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegistryError {
    InvalidManifest,
    IncompatibleVersion,
    DuplicateDriver,
    UnknownDriver,
    AlreadyActive,
    InactiveDriver,
    UnsupportedCapability,
    PermissionDenied,
    InvalidConfiguration,
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidManifest => "Invalid driver manifest",
            Self::IncompatibleVersion => {
                "Driver requires an incompatible API or application version"
            }
            Self::DuplicateDriver => {
                "A driver for this engine or manifest ID is already registered"
            }
            Self::UnknownDriver => "No registered driver for this engine",
            Self::AlreadyActive => "Driver already active",
            Self::InactiveDriver => "Driver is inactive",
            Self::UnsupportedCapability => "Driver does not expose this capability",
            Self::PermissionDenied => "The application did not grant a required driver permission",
            Self::InvalidConfiguration => "Invalid driver configuration",
        })
    }
}

impl std::error::Error for RegistryError {}

struct Driver<T> {
    manifest: Manifest,
    implementation: T,
    approved: BTreeSet<Permission>,
    config: Option<ExtensionConfig>,
}

/// Holds trusted application-linked implementations, indexed by storage engine.
pub struct DriverRegistry<T> {
    app_version: Version,
    drivers: BTreeMap<Engine, Driver<T>>,
}

/// An immutable view of an active driver's implementation and validated settings.
pub struct ActiveDriver<'a, T> {
    pub implementation: &'a T,
    pub config: &'a ExtensionConfig,
}

impl<T> DriverRegistry<T> {
    pub fn new(app_version: Version) -> Self {
        Self {
            app_version,
            drivers: BTreeMap::new(),
        }
    }

    pub fn register(
        &mut self,
        manifest: Manifest,
        implementation: T,
        approved: BTreeSet<Permission>,
    ) -> Result<(), RegistryError> {
        manifest.validate()?;
        if manifest.api_version != EXTENSION_API_VERSION
            || !manifest.compatible_app.matches(&self.app_version)
        {
            return Err(RegistryError::IncompatibleVersion);
        }
        if self.drivers.contains_key(&manifest.engine)
            || self
                .drivers
                .values()
                .any(|driver| driver.manifest.id == manifest.id)
        {
            return Err(RegistryError::DuplicateDriver);
        }
        if !approved.is_subset(&manifest.permissions) {
            return Err(RegistryError::PermissionDenied);
        }
        self.drivers.insert(
            manifest.engine,
            Driver {
                manifest,
                implementation,
                approved,
                config: None,
            },
        );
        Ok(())
    }

    pub fn activate(
        &mut self,
        engine: Engine,
        settings: &ExtensionConfig,
    ) -> Result<(), RegistryError> {
        let driver = self
            .drivers
            .get_mut(&engine)
            .ok_or(RegistryError::UnknownDriver)?;
        if driver.config.is_some() {
            return Err(RegistryError::AlreadyActive);
        }
        if !driver
            .approved
            .contains(&permission(engine, Capability::Connect))
        {
            return Err(RegistryError::PermissionDenied);
        }
        if settings
            .keys()
            .any(|key| !driver.manifest.settings.contains_key(key))
        {
            return Err(RegistryError::InvalidConfiguration);
        }
        let mut config = BTreeMap::new();
        for (key, spec) in &driver.manifest.settings {
            let value = settings
                .get(key)
                .cloned()
                .unwrap_or_else(|| spec.default_value());
            if !spec.accepts(&value) {
                return Err(RegistryError::InvalidConfiguration);
            }
            config.insert(key.clone(), value);
        }
        driver.config = Some(config);
        Ok(())
    }

    pub fn deactivate(&mut self, engine: Engine) -> Result<(), RegistryError> {
        let driver = self
            .drivers
            .get_mut(&engine)
            .ok_or(RegistryError::UnknownDriver)?;
        driver.config = None;
        Ok(())
    }

    pub fn manifests(&self) -> impl Iterator<Item = &Manifest> {
        self.drivers.values().map(|driver| &driver.manifest)
    }

    pub fn resolve(
        &self,
        engine: Engine,
        capability: Capability,
    ) -> Result<ActiveDriver<'_, T>, RegistryError> {
        let driver = self
            .drivers
            .get(&engine)
            .ok_or(RegistryError::UnknownDriver)?;
        let config = driver
            .config
            .as_ref()
            .ok_or(RegistryError::InactiveDriver)?;
        if !driver.manifest.capabilities.contains(&capability) {
            return Err(RegistryError::UnsupportedCapability);
        }
        if !driver.approved.contains(&permission(engine, capability)) {
            return Err(RegistryError::PermissionDenied);
        }
        Ok(ActiveDriver {
            implementation: &driver.implementation,
            config,
        })
    }
}

impl Manifest {
    fn validate(&self) -> Result<(), RegistryError> {
        if !valid_id(&self.id)
            || self.settings.len() > MAX_SETTINGS
            || !self.capabilities.contains(&Capability::Connect)
            || (self.engine == Engine::Sqlite && self.capabilities.contains(&Capability::SshTunnel))
            || self
                .capabilities
                .iter()
                .any(|&item| !self.permissions.contains(&permission(self.engine, item)))
        {
            return Err(RegistryError::InvalidManifest);
        }
        for (key, spec) in &self.settings {
            if !valid_id(key) {
                return Err(RegistryError::InvalidManifest);
            }
            if let Setting::Choice { default, values } = spec
                && (values.len() > MAX_CHOICES
                    || !values.contains(default)
                    || values.iter().any(|value| !valid_id(value)))
            {
                return Err(RegistryError::InvalidManifest);
            }
        }
        Ok(())
    }
}

impl Setting {
    fn default_value(&self) -> SettingValue {
        match self {
            Self::Bool { default } => SettingValue::Bool(*default),
            Self::Choice { default, .. } => SettingValue::Choice(default.clone()),
        }
    }

    fn accepts(&self, value: &SettingValue) -> bool {
        match (self, value) {
            (Self::Bool { .. }, SettingValue::Bool(_)) => true,
            (Self::Choice { values, .. }, SettingValue::Choice(value)) => values.contains(value),
            _ => false,
        }
    }
}

fn valid_id(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'-' | b'_')
        })
}

fn permission(engine: Engine, capability: Capability) -> Permission {
    match capability {
        Capability::Connect if engine == Engine::Sqlite => Permission::OpenSelectedDatabase,
        Capability::Connect => Permission::ConnectToDatabaseEndpoint,
        Capability::Browse => Permission::ReadMetadata,
        Capability::Query => Permission::ExecuteUserSql,
        Capability::EditRows => Permission::EditRows,
        Capability::DesignSchema => Permission::ModifySchema,
        Capability::SshTunnel => Permission::ForwardDatabaseEndpoint,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Manifest {
        Manifest {
            id: "anandb.postgresql".into(),
            version: Version::new(0, 1, 0),
            api_version: EXTENSION_API_VERSION,
            compatible_app: VersionReq::parse(">=0.1.0, <2.0.0").unwrap(),
            engine: Engine::PostgreSql,
            capabilities: [Capability::Connect, Capability::Query].into(),
            permissions: [
                Permission::ConnectToDatabaseEndpoint,
                Permission::ExecuteUserSql,
            ]
            .into(),
            settings: BTreeMap::from([(
                "mode".into(),
                Setting::Choice {
                    default: "ordinary".into(),
                    values: ["ordinary".into(), "read_only".into()].into(),
                },
            )]),
        }
    }

    #[test]
    fn validates_defaults_and_enforces_permission_grants() {
        let mut registry = DriverRegistry::new(Version::new(1, 0, 0));
        let engine = Engine::PostgreSql;
        registry
            .register(sample(), 10, [Permission::ConnectToDatabaseEndpoint].into())
            .unwrap();
        assert!(matches!(
            registry.resolve(engine, Capability::Connect),
            Err(RegistryError::InactiveDriver)
        ));
        assert_eq!(
            registry.activate(
                engine,
                &BTreeMap::from([("mode".into(), SettingValue::Choice("other".into()))])
            ),
            Err(RegistryError::InvalidConfiguration)
        );
        registry.activate(engine, &BTreeMap::new()).unwrap();
        let active = registry.resolve(engine, Capability::Connect).unwrap();
        assert_eq!(*active.implementation, 10);
        assert_eq!(
            active.config["mode"],
            SettingValue::Choice("ordinary".into())
        );
        assert!(matches!(
            registry.resolve(engine, Capability::Query),
            Err(RegistryError::PermissionDenied)
        ));
        registry.deactivate(engine).unwrap();
        assert!(matches!(
            registry.resolve(engine, Capability::Connect),
            Err(RegistryError::InactiveDriver)
        ));
    }

    #[test]
    fn rejects_incompatible_and_undeclared_registrations() {
        let mut registry = DriverRegistry::new(Version::new(1, 0, 0));
        let mut manifest = sample();
        manifest.api_version += 1;
        assert_eq!(
            registry.register(manifest, (), BTreeSet::new()),
            Err(RegistryError::IncompatibleVersion)
        );
        let mut manifest = sample();
        manifest.permissions.remove(&Permission::ExecuteUserSql);
        assert_eq!(
            registry.register(manifest, (), BTreeSet::new()),
            Err(RegistryError::InvalidManifest)
        );
        assert_eq!(
            registry.register(sample(), (), [Permission::ModifySchema].into()),
            Err(RegistryError::PermissionDenied)
        );
        registry.register(sample(), (), BTreeSet::new()).unwrap();
        assert_eq!(
            registry.register(sample(), (), BTreeSet::new()),
            Err(RegistryError::DuplicateDriver)
        );
    }
}
