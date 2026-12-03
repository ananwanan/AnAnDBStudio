# Built-in driver extensions

`anandb-extensions` registers application-linked driver implementations by engine. A manifest declares its ID, extension version, extension API version, compatible application SemVer range, capabilities, permission requests, and optional settings. Browser metadata continues to come from the opened driver and its server version.

The desktop composition root supplies approved permissions as a separate argument when registering the driver. Activation validates the application's settings for the manifest and applies defaults atomically. A driver operation resolves its capability through the active registry, which verifies its declaration and grant. Deactivation blocks new resolutions. Connection owners close existing sessions and jobs before changing a driver's lifecycle.

| Capability | Required permission |
| --- | --- |
| Connect to SQLite | Open a selected database |
| Connect to a server database | Connect to the configured database endpoint |
| Browse | Read metadata |
| Query | Execute user SQL |
| Edit rows | Apply row changes |
| Design schema | Modify schema |
| SSH tunnel | Forward the configured database endpoint |

An API version change requires updating `EXTENSION_API_VERSION` and validating affected drivers. The engine registration is unique, with an additional uniqueness check on manifest IDs. Keep setting keys and choices short, stable identifiers. Supported settings are Boolean values and enumerated choices. Credentials and filesystem paths belong to the host's separate connection services.

Driver code executes as part of the trusted application. The registry controls application dispatch and lifecycle. System-level isolation would require a separate runtime and permission enforcement. Third-party binaries are outside this API.

This crate uses SemVer and Serde, both MIT OR Apache-2.0. Desktop file selection tokens use UUID, also MIT OR Apache-2.0.
