//! Undo the changes between the original and applied snapshots. Comparing
//! whole files blocks restore after clients save unrelated preferences/auth.
use super::{Backup, Snapshot};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Map, Value};
use std::{collections::BTreeSet, fs, path::Path};

fn conflict(location: &str) -> String {
    format!("{location} changed after ModelDeck applied it; restore was stopped to preserve those edits")
}

/// Three-way inverse: undo only original -> applied, preserving other edits.
/// Missing and null are distinct, including for newly created settings files.
fn unapply(
    original: Option<&Value>,
    applied: Option<&Value>,
    current: Option<&Value>,
    location: &str,
    strict: bool,
) -> Result<Option<Value>, String> {
    if original == applied || current == original {
        return Ok(current.cloned());
    }
    if current == applied {
        return Ok(original.cloned());
    }
    if let Some(Value::Object(current)) = current {
        if original.is_none_or(Value::is_object) && applied.is_none_or(Value::is_object) {
            let empty = Map::new();
            let original_map = original.and_then(Value::as_object).unwrap_or(&empty);
            let applied_map = applied.and_then(Value::as_object).unwrap_or(&empty);
            let keys: BTreeSet<_> = original_map.keys().chain(applied_map.keys()).collect();
            let mut restored = current.clone();
            for key in keys {
                match unapply(
                    original_map.get(key),
                    applied_map.get(key),
                    current.get(key),
                    &format!("{location}.{key}"),
                    strict,
                )? {
                    Some(value) => {
                        restored.insert(key.clone(), value);
                    }
                    None => {
                        restored.remove(key);
                    }
                }
            }
            return Ok(if original.is_none() && restored.is_empty() {
                None
            } else {
                Some(Value::Object(restored))
            });
        }
    }
    // Native provider/model lists have stable identities. Preserve providers
    // added later instead of treating the entire list as a conflicting value.
    if let Some(Value::Array(current)) = current {
        if original.is_none_or(Value::is_array) && applied.is_none_or(Value::is_array) {
            let original_missing = original.is_none();
            let original = original
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let applied = applied
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            for field in ["name", "id", "modelId", ""] {
                let identity = |v: &Value| {
                    if field.is_empty() {
                        v.as_str()
                    } else {
                        v.get(field).and_then(Value::as_str)
                    }
                    .map(str::to_owned)
                };
                let unique = |rows: &[Value]| {
                    let keys: Option<BTreeSet<_>> = rows.iter().map(&identity).collect();
                    keys.is_some_and(|keys| keys.len() == rows.len())
                };
                if ![original, applied, current.as_slice()]
                    .into_iter()
                    .all(unique)
                {
                    continue;
                }
                let keys: BTreeSet<_> = original
                    .iter()
                    .chain(applied)
                    .filter_map(&identity)
                    .collect();
                let mut restored = current.clone();
                for key in keys {
                    let find = |rows: &[Value]| {
                        rows.iter().position(|v| identity(v).as_ref() == Some(&key))
                    };
                    let old = find(original).map(|i| &original[i]);
                    let expected = find(applied).map(|i| &applied[i]);
                    let now = find(current).map(|i| &current[i]);
                    // Do not include list identities in errors: they may be
                    // user-provided strings (including credential values).
                    let value = unapply(old, expected, now, location, strict)?;
                    match (find(&restored), value) {
                        (Some(i), Some(value)) => restored[i] = value,
                        (Some(i), None) => {
                            restored.remove(i);
                        }
                        (None, Some(value)) => restored.push(value),
                        (None, None) => {}
                    }
                }
                return Ok(if original_missing && restored.is_empty() {
                    None
                } else {
                    Some(Value::Array(restored))
                });
            }
        }
    }
    if strict {
        Err(conflict(location))
    } else {
        Ok(original.cloned())
    }
}

pub(super) fn parse(path: &Path, bytes: Option<&[u8]>) -> Result<Option<Value>, String> {
    let Some(bytes) = bytes else { return Ok(None) };
    let invalid = || {
        format!(
            "Cannot safely restore {}: invalid configuration",
            path.display()
        )
    };
    let text = std::str::from_utf8(bytes).map_err(|_| invalid())?;
    let value = match path.extension().and_then(|s| s.to_str()) {
        Some("json" | "jsonc") => json5::from_str(text).map_err(|_| invalid())?,
        Some("toml") => {
            let value: toml::Value = toml::from_str(text).map_err(|_| invalid())?;
            serde_json::to_value(value).map_err(|_| invalid())?
        }
        Some("yaml" | "yml") => serde_yaml::from_str(text).map_err(|_| invalid())?,
        _ => return Err(conflict(&path.display().to_string())),
    };
    Ok(Some(value))
}

fn patch_toml(current: &mut toml_edit::Table, target: &toml_edit::Table, old: &Value, new: &Value) {
    let keys: BTreeSet<_> = old
        .as_object()
        .into_iter()
        .flat_map(|v| v.keys())
        .chain(new.as_object().into_iter().flat_map(|v| v.keys()))
        .collect();
    for key in keys {
        if old.get(key) == new.get(key) {
            continue;
        }
        match (
            current.get_mut(key).and_then(toml_edit::Item::as_table_mut),
            target.get(key).and_then(toml_edit::Item::as_table),
        ) {
            (Some(current), Some(target)) => patch_toml(current, target, &old[key], &new[key]),
            _ => match target.get(key) {
                Some(value) => {
                    current.insert(key, value.clone());
                }
                None => {
                    current.remove(key);
                }
            },
        }
    }
}

pub(super) fn encode(
    path: &Path,
    current: &[u8],
    old: &Value,
    value: &Value,
) -> Result<Vec<u8>, String> {
    let error = || {
        format!(
            "Cannot serialize restored configuration: {}",
            path.display()
        )
    };
    match path.extension().and_then(|s| s.to_str()) {
        Some("toml") => {
            // Keep comments/formatting in untouched TOML settings.
            let mut doc: toml_edit::DocumentMut = std::str::from_utf8(current)
                .map_err(|_| error())?
                .parse()
                .map_err(|_| error())?;
            let target: toml_edit::DocumentMut = toml::to_string_pretty(value)
                .map_err(|_| error())?
                .parse()
                .map_err(|_| error())?;
            patch_toml(doc.as_table_mut(), target.as_table(), old, value);
            Ok(doc.to_string().into_bytes())
        }
        Some("yaml" | "yml") => serde_yaml::to_string(value)
            .map(String::into_bytes)
            .map_err(|_| error()),
        _ => serde_json::to_vec_pretty(value).map_err(|_| error()),
    }
}

pub(super) fn files(backup: &Backup, before: &[Snapshot]) -> Result<Vec<Snapshot>, String> {
    plan_files(backup, before, true)
}

/// A reapply must not turn unrelated edits made since the previous apply into
/// ModelDeck-owned changes in the next backup's original -> applied diff.
pub(super) fn baseline(
    client: &str,
    backup: &Backup,
    before: &[Snapshot],
) -> Result<Vec<Snapshot>, String> {
    if client == "cursor" {
        cursor_plan(backup, before, false)
    } else {
        plan_files(backup, before, false)
    }
}

fn plan_files(backup: &Backup, before: &[Snapshot], strict: bool) -> Result<Vec<Snapshot>, String> {
    before
        .iter()
        .map(|current| {
            let original = backup.original.iter().find(|s| s.path == current.path);
            let applied = backup.applied.iter().find(|s| s.path == current.path);
            let (Some(original), Some(applied)) = (original, applied) else {
                return if strict {
                    Err(format!(
                        "Native configuration backup is incomplete: {}",
                        current.path.display()
                    ))
                } else {
                    Ok(current.clone())
                };
            };
            if original.bytes == applied.bytes || current.bytes == original.bytes {
                return Ok(current.clone());
            }
            if current.bytes == applied.bytes {
                return Ok(original.clone());
            }
            let parsed = (|| {
                Ok((
                    parse(&current.path, original.bytes.as_deref())?,
                    parse(&current.path, applied.bytes.as_deref())?,
                    parse(&current.path, current.bytes.as_deref())?,
                ))
            })();
            let (old, expected, now) = match parsed {
                Ok(values) => values,
                Err(error) => {
                    return if strict {
                        Err(error)
                    } else {
                        Ok(original.clone())
                    }
                }
            };
            let restored = unapply(
                old.as_ref(),
                expected.as_ref(),
                now.as_ref(),
                &current.path.display().to_string(),
                strict,
            )?;
            let mut snapshot = current.clone();
            if restored == now {
                return Ok(snapshot);
            }
            snapshot.bytes = restored
                .as_ref()
                .map(|value| {
                    encode(
                        &current.path,
                        current.bytes.as_deref().unwrap_or_default(),
                        now.as_ref().unwrap_or(&Value::Null),
                        value,
                    )
                })
                .transpose()?;
            Ok(snapshot)
        })
        .collect()
}

pub(super) fn cursor_copy(
    snapshots: &[Snapshot],
) -> Result<(tempfile::TempDir, Connection), String> {
    let directory = tempfile::tempdir().map_err(|e| e.to_string())?;
    for snapshot in snapshots {
        if let Some(bytes) = &snapshot.bytes {
            let name = snapshot
                .path
                .file_name()
                .ok_or("Invalid Cursor backup path")?;
            crate::config::atomic_write_private(&directory.path().join(name), bytes)
                .map_err(|e| e.to_string())?;
        }
    }
    let path = directory.path().join("state.vscdb");
    let connection = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)
        .map_err(|e| format!("Cannot read Cursor configuration snapshot: {e}"))?;
    Ok((directory, connection))
}

pub(super) fn cursor(backup: &Backup, before: &[Snapshot]) -> Result<Vec<Snapshot>, String> {
    cursor_plan(backup, before, true)
}

fn cursor_plan(
    backup: &Backup,
    before: &[Snapshot],
    strict: bool,
) -> Result<Vec<Snapshot>, String> {
    if before
        .iter()
        .chain(&backup.original)
        .chain(&backup.applied)
        .all(|s| s.bytes.is_none())
    {
        return Ok(before.to_vec());
    }
    // Work on copies of the DB + WAL so restored bytes retain current sessions,
    // auth and unrelated ItemTable rows. Never roll the live database back.
    let (_original_dir, original) = cursor_copy(&backup.original)?;
    let (_applied_dir, applied) = cursor_copy(&backup.applied)?;
    let (current_dir, mut current) = cursor_copy(before)?;
    let tx = current.transaction().map_err(|e| e.to_string())?;
    for key in [
        crate::model_clients::native::CURSOR_STORAGE,
        "cursorAuth/openAIKey",
    ] {
        let read = |conn: &Connection| -> Result<Option<Value>, String> {
            let raw: Option<String> = conn
                .query_row("SELECT value FROM ItemTable WHERE key=?1", [key], |r| {
                    r.get(0)
                })
                .optional()
                .map_err(|e| e.to_string())?;
            raw.map(|raw| {
                if key == "cursorAuth/openAIKey" {
                    Ok(Value::String(raw))
                } else {
                    serde_json::from_str(&raw)
                        .map_err(|_| "Invalid Cursor model storage".to_string())
                }
            })
            .transpose()
        };
        let old = read(&original)?;
        let expected = read(&applied)?;
        let now = read(&tx)?;
        let restored = unapply(
            old.as_ref(),
            expected.as_ref(),
            now.as_ref(),
            &format!("Cursor.{key}"),
            strict,
        )?;
        if restored == now {
            continue;
        }
        match restored {
            Some(value) => {
                let raw = if key == "cursorAuth/openAIKey" {
                    value
                        .as_str()
                        .ok_or("Invalid Cursor API key snapshot")?
                        .to_owned()
                } else {
                    value.to_string()
                };
                tx.execute(
                    "INSERT OR REPLACE INTO ItemTable(key,value) VALUES(?1,?2)",
                    rusqlite::params![key, raw],
                )
                .map_err(|e| e.to_string())?;
            }
            None => {
                tx.execute("DELETE FROM ItemTable WHERE key=?1", [key])
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    current.close().map_err(|(_, e)| e.to_string())?;
    let bytes = fs::read(current_dir.path().join("state.vscdb")).map_err(|e| e.to_string())?;
    Ok(before
        .iter()
        .map(|snapshot| {
            let mut restored = snapshot.clone();
            restored.bytes = (snapshot.path.file_name().and_then(|s| s.to_str())
                == Some("state.vscdb"))
            .then(|| bytes.clone());
            restored
        })
        .collect())
}
