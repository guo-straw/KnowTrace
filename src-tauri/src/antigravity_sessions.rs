use chrono::{DateTime, Utc};
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};

pub const CLI: &str = "antigravity-cli";
pub const APP: &str = "antigravity-app";

pub fn directory(source: &str) -> Option<PathBuf> {
    let folder = if source == CLI { CLI } else { "antigravity" };
    dirs::home_dir().map(|home| home.join(".gemini").join(folder))
}

pub struct Session {
    pub id: String,
    pub title: String,
    pub parent: String,
    pub cwd: String,
    pub idle: bool,
    pub file: PathBuf,
    pub steps: Vec<Step>,
}

pub struct Step {
    pub index: i64,
    pub kind: i64,
    pub done: bool,
    pub at: Option<DateTime<Utc>>,
    pub text: String,
    pub tokens: Option<crate::usage::Tokens>,
}

fn open(path: &Path) -> Result<Connection, String> {
    let mut uri = url::Url::from_file_path(path).map_err(|_| "Antigravity 会话路径无效")?;
    uri.query_pairs_mut().append_pair("mode", "ro");
    if !path.with_extension("db-wal").exists() {
        uri.query_pairs_mut().append_pair("immutable", "1");
    }
    Connection::open_with_flags(
        uri.as_str(),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )
    .map_err(|e| e.to_string())
}

pub fn read(
    directory: &Path,
    modified_since: Option<DateTime<Utc>>,
) -> Result<Vec<Session>, String> {
    let index = directory.join("conversation_summaries.db");
    if !index.is_file() {
        return Ok(Vec::new());
    }
    let db = open(&index)?;
    let mut query = db.prepare(
        "SELECT conversation_id,title,parent_conversation_id,workspace_uris,status,not_fully_idle,last_modified_time
         FROM conversation_summaries WHERE NOT killed",
    ).map_err(|e| e.to_string())?;
    let rows = query
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, bool>(5)?,
                row.get::<_, String>(6)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut result = Vec::new();
    for row in rows {
        let (id, title, parent, workspace, status, busy, modified) =
            row.map_err(|e| e.to_string())?;
        if modified_since.is_some_and(|since| {
            DateTime::parse_from_rfc3339(&modified.replace(' ', "T")).is_ok_and(|at| at < since)
        }) {
            continue;
        }
        let directory_path = serde_json::from_str::<Vec<String>>(&workspace)
            .unwrap_or_default()
            .iter()
            .filter_map(|uri| url::Url::parse(uri).ok()?.to_file_path().ok())
            .next();
        if directory_path
            .as_ref()
            .and_then(|path| path.file_name())
            .is_some_and(|name| name.to_string_lossy().starts_with("knowtrace-agy-"))
        {
            continue;
        }
        if !id
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
            || id.len() != 36
        {
            continue;
        }
        let file = directory.join("conversations").join(format!("{id}.db"));
        if !file.is_file() {
            continue;
        }
        let db = open(&file)?;
        let mut query = db.prepare("SELECT idx,step_type,status,metadata,step_payload FROM steps WHERE step_type IN (14,15) ORDER BY idx")
            .map_err(|e| e.to_string())?;
        let steps = query
            .query_map([], |row| {
                let kind: i64 = row.get(1)?;
                let meta: Option<Vec<u8>> = row.get(3)?;
                let payload: Option<Vec<u8>> = row.get(4)?;
                let meta = Message(meta.as_deref().unwrap_or_default());
                let payload = Message(payload.as_deref().unwrap_or_default());
                let at = meta
                    .message(8)
                    .or_else(|| meta.message(1))
                    .and_then(|time| {
                        DateTime::from_timestamp(
                            time.integer(1)?,
                            time.integer(2).unwrap_or_default().try_into().ok()?,
                        )
                    });
                Ok(Step {
                    index: row.get(0)?,
                    kind,
                    done: row.get::<_, i64>(2)? == 3,
                    at,
                    text: if kind == 14 {
                        payload.message(19).and_then(|m| m.text(2))
                    } else {
                        payload.message(20).and_then(|m| m.text(1))
                    }
                    .unwrap_or_default()
                    .into(),
                    tokens: (kind == 15)
                        .then(|| {
                            meta.message(9).and_then(|usage| {
                                Some(crate::usage::Tokens {
                                    input: usage.integer(2)?,
                                    output: usage.integer(3)?,
                                    reasoning: usage.integer(9),
                                    ..Default::default()
                                })
                            })
                        })
                        .flatten(),
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        result.push(Session {
            id,
            title,
            parent,
            cwd: directory_path
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            idle: !busy && status == "CASCADE_RUN_STATUS_IDLE",
            file,
            steps,
        });
    }
    Ok(result)
}

// Native trajectory rows store Protocol Buffer fields; only the fields backed by the local format are read.
#[derive(Clone, Copy)]
struct Message<'a>(&'a [u8]);

enum Field<'a> {
    Integer(i64),
    Bytes(&'a [u8]),
    Fixed,
}

impl<'a> Message<'a> {
    fn field(self, tag: u64) -> Option<Field<'a>> {
        let mut bytes = self.0;
        while !bytes.is_empty() {
            let key = varint(&mut bytes)?;
            let value = match key & 7 {
                0 => Field::Integer(varint(&mut bytes)? as i64),
                2 => {
                    let size = usize::try_from(varint(&mut bytes)?).ok()?;
                    Field::Bytes(take(&mut bytes, size)?)
                }
                1 => {
                    take(&mut bytes, 8)?;
                    Field::Fixed
                }
                5 => {
                    take(&mut bytes, 4)?;
                    Field::Fixed
                }
                _ => return None,
            };
            if key >> 3 == tag {
                return Some(value);
            }
        }
        None
    }

    fn message(self, tag: u64) -> Option<Self> {
        match self.field(tag)? {
            Field::Bytes(bytes) => Some(Self(bytes)),
            _ => None,
        }
    }

    fn text(self, tag: u64) -> Option<&'a str> {
        std::str::from_utf8(self.message(tag)?.0).ok()
    }

    fn integer(self, tag: u64) -> Option<i64> {
        match self.field(tag)? {
            Field::Integer(value) => Some(value),
            _ => None,
        }
    }
}

fn varint(bytes: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let byte = take(bytes, 1)?[0];
        value |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(value);
        }
    }
    None
}

fn take<'a>(bytes: &mut &'a [u8], size: usize) -> Option<&'a [u8]> {
    let (value, rest) = bytes.split_at_checked(size)?;
    *bytes = rest;
    Some(value)
}

#[cfg(test)]
pub(crate) fn fixture(root: &Path, id: &str, cwd: &str) {
    use rusqlite::params;
    std::fs::create_dir_all(root.join("conversations")).unwrap();
    let index = Connection::open(root.join("conversation_summaries.db")).unwrap();
    index.execute_batch("CREATE TABLE conversation_summaries(conversation_id,title,parent_conversation_id,workspace_uris,status,not_fully_idle,last_modified_time,killed)").unwrap();
    let workspace = serde_json::json!([url::Url::from_directory_path(cwd).unwrap()]);
    index.execute("INSERT INTO conversation_summaries VALUES(?1,'Test','',?2,'CASCADE_RUN_STATUS_IDLE',0,'2026-12-04T15:20:00Z',0)", params![id, workspace.to_string()]).unwrap();
    let db = Connection::open(root.join("conversations").join(format!("{id}.db"))).unwrap();
    db.execute_batch("CREATE TABLE steps(idx INTEGER,step_type INTEGER,status INTEGER,metadata BLOB,step_payload BLOB)").unwrap();
    // The input and output fields use the same native field tags as a captured agy session.
    let time = [0x08, 0xa0, 0xb4, 0xcb, 0xd8, 0x06];
    let mut user_meta = vec![0x0a, time.len() as u8];
    user_meta.extend(time);
    let mut answer_meta = user_meta.clone();
    answer_meta.extend([0x4a, 6, 0x10, 60, 0x18, 20, 0x48, 5]);
    let user = [0x9a, 0x01, 0x05, 0x12, 0x03, b'a', b's', b'k'];
    let answer = [0xa2, 0x01, 0x05, 0x0a, 0x03, b'y', b'e', b's'];
    db.execute(
        "INSERT INTO steps VALUES(0,14,3,?1,?2),(1,15,3,?3,?4)",
        params![user_meta, &user[..], answer_meta, &answer[..]],
    )
    .unwrap();
}
