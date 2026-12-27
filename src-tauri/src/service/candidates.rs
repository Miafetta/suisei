//! 按需列出可修复会话：只读 SQLite 元数据和可选的会话改名索引，不读取会话正文。
use anyhow::{anyhow, Result};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

const MAX_TITLE_CHARS: usize = 80;
const MAX_INDEX_BYTES: u64 = 8 * 1024 * 1024;
const MAX_INDEX_LINES: usize = 50_000;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub id: String,
    pub title: String,
    pub project: String,
    pub updated_at: i64,
    pub archived: bool,
    pub hits: usize,
}

fn is_bidi_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

/// 展平为单行并限制显示长度；双向控制字符直接丢弃，正常的从右向左文字保留。
fn short_title(raw: &str) -> String {
    let mut out = String::new();
    let mut count = 0usize;
    let mut clipped = false;
    for ch in raw.chars() {
        if is_bidi_control(ch) {
            continue;
        }
        if ch.is_whitespace() || ch.is_control() {
            if count > 0 && !out.ends_with(' ') {
                out.push(' ');
            }
        } else if count < MAX_TITLE_CHARS {
            out.push(ch);
            count += 1;
        } else {
            clipped = true;
            break;
        }
    }
    while out.ends_with(' ') {
        out.pop();
    }
    if clipped {
        out.push('…');
    }
    out
}

fn pick_title(name: Option<&str>, indexed: Option<&str>, db_title: Option<&str>) -> String {
    for raw in [name, indexed, db_title] {
        let title = short_title(raw.unwrap_or(""));
        if !title.is_empty() {
            return title;
        }
    }
    String::new()
}

/// 只取工作目录的最末一级，不把完整路径带给界面。
fn project_name(cwd: Option<&str>) -> String {
    let last = cwd
        .unwrap_or_default()
        .rsplit(['/', '\\'])
        .find(|s| !s.is_empty())
        .unwrap_or_default();
    if matches!(last, "." | ".." | "~") || (last.len() == 2 && last.ends_with(':')) {
        return String::new();
    }
    short_title(last)
}

fn updated_ms(ms: Option<i64>, seconds: Option<i64>) -> i64 {
    // Keep corrupt dates from invalidating the entire desktop snapshot.
    ms.filter(|v| (1..=8_640_000_000_000_000).contains(v))
        .or_else(|| {
            seconds
                .filter(|v| (1..=8_640_000_000_000).contains(v))
                .map(|v| v * 1_000)
        })
        .unwrap_or(0)
}

#[derive(Deserialize)]
struct IndexLine {
    id: String,
    thread_name: String,
}

/// 可选索引：缺文件、非普通文件、重定向或超限时均放弃；逐行解析，坏行跳过。
fn read_index(home: &Path) -> HashMap<String, String> {
    let mut latest = HashMap::new();
    let path = home.join("session_index.jsonl");
    let Ok(meta) = fs::symlink_metadata(&path) else {
        return latest;
    };
    if !meta.is_file() || crate::redirected(&meta) || meta.len() > MAX_INDEX_BYTES {
        return latest;
    }
    let (Ok(real_home), Ok(real_path)) = (fs::canonicalize(home), fs::canonicalize(&path)) else {
        return latest;
    };
    if real_path.parent() != Some(real_home.as_path()) {
        return latest;
    }
    let Ok(file) = File::open(&path) else {
        return latest;
    };
    let Ok(opened) = file.metadata() else {
        return latest;
    };
    if !opened.is_file() || opened.len() > MAX_INDEX_BYTES {
        return latest;
    }
    let mut data = Vec::new();
    if file
        .take(MAX_INDEX_BYTES + 1)
        .read_to_end(&mut data)
        .is_err()
        || data.len() as u64 > MAX_INDEX_BYTES
    {
        return latest;
    }
    // Names are appended. Apply the budget from the newest end of the index.
    for line in data.rsplit(|b| *b == b'\n').take(MAX_INDEX_LINES) {
        let Ok(entry) = serde_json::from_slice::<IndexLine>(line) else {
            continue;
        };
        if entry.id.is_empty() || latest.contains_key(&entry.id) {
            continue;
        }
        let title = short_title(&entry.thread_name);
        if !title.is_empty() {
            latest.insert(entry.id, title);
        }
    }
    latest
}

pub(super) fn list(
    db: &Connection,
    home: &Path,
    hits: &BTreeMap<String, usize>,
) -> Result<Vec<Candidate>> {
    if hits.is_empty() {
        return Ok(Vec::new());
    }
    query(db, home, |id| hits.get(id).copied().filter(|n| *n > 0))
}

pub(super) fn busy_titles(
    db: &Connection,
    home: &Path,
    held: &std::collections::BTreeSet<String>,
) -> Result<Vec<String>> {
    let rows = query(db, home, |id| held.contains(id).then_some(0))?;
    Ok(rows
        .into_iter()
        .filter(|item| !item.title.is_empty() && item.title != item.id)
        .take(2)
        .map(|item| item.title.chars().take(36).collect())
        .collect())
}

fn query(
    db: &Connection,
    home: &Path,
    select: impl Fn(&str) -> Option<usize>,
) -> Result<Vec<Candidate>> {
    let columns = db
        .prepare("PRAGMA table_info(threads)")
        .and_then(|mut stmt| {
            stmt.query_map([], |row| row.get::<_, String>(1))?
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .map_err(|_| anyhow!("sessions_unavailable"))?;
    let column = |name: &str, kind: &str| {
        if columns.iter().any(|c| c.eq_ignore_ascii_case(name)) {
            format!("CAST({name} AS {kind})")
        } else {
            "NULL".to_owned()
        }
    };
    let sql = format!(
        "SELECT id, {}, {}, {}, {}, {}, {} FROM threads",
        column("name", "TEXT"),
        column("title", "TEXT"),
        column("archived", "INTEGER"),
        column("cwd", "TEXT"),
        column("updated_at_ms", "INTEGER"),
        column("updated_at", "INTEGER"),
    );
    let mut statement = db
        .prepare(&sql)
        .map_err(|_| anyhow!("sessions_unavailable"))?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<i64>>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<i64>>(5)?,
                row.get::<_, Option<i64>>(6)?,
            ))
        })
        .map_err(|_| anyhow!("sessions_unavailable"))?;
    let index = read_index(home);
    let mut items = Vec::new();
    for row in rows {
        let (id, name, db_title, archived, cwd, ms, seconds) =
            row.map_err(|_| anyhow!("sessions_unavailable"))?;
        if id.is_empty() {
            continue;
        }
        let Some(hit_count) = select(&id) else {
            continue;
        };
        let title = pick_title(
            name.as_deref(),
            index.get(&id).map(String::as_str),
            db_title.as_deref(),
        );
        items.push(Candidate {
            id,
            title,
            project: project_name(cwd.as_deref()),
            updated_at: updated_ms(ms, seconds),
            archived: archived.unwrap_or(0) != 0,
            hits: hit_count,
        });
    }
    items.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn db_with(columns: &str) -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(&format!("CREATE TABLE threads ({columns});"))
            .unwrap();
        db
    }

    fn by_id<'a>(items: &'a [Candidate], id: &str) -> &'a Candidate {
        items.iter().find(|c| c.id == id).unwrap()
    }

    fn hits(ids: &[&str]) -> BTreeMap<String, usize> {
        ids.iter().map(|id| ((*id).to_owned(), 1)).collect()
    }

    #[test]
    fn titles_are_single_line_bounded_and_drop_directional_controls() {
        assert_eq!(short_title(" \r\n\t"), "");
        assert_eq!(short_title("  Hello\r\n\tworld  "), "Hello world");
        assert_eq!(short_title("safe\u{202e}name\u{2066}\u{2069}"), "safename");
        assert_eq!(short_title("\u{200e}שלום\u{200f}"), "שלום");
        let long = format!("{}\n{}", "a".repeat(100), "b".repeat(100));
        let short = short_title(&long);
        assert!(!short.contains('\n'));
        assert!(short.ends_with('…'));
        assert_eq!(short.chars().count(), MAX_TITLE_CHARS + 1);
    }

    #[test]
    fn candidates_serialize_camel_case_metadata() {
        let candidate = Candidate {
            id: "thread".into(),
            title: "Title".into(),
            project: "proj".into(),
            updated_at: 1_700_000_000_123,
            archived: true,
            hits: 7,
        };
        let value = serde_json::to_value(&candidate).unwrap();
        let mut keys: Vec<&str> = value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec!["archived", "hits", "id", "project", "title", "updatedAt"]
        );
        assert_eq!(value["updatedAt"], 1_700_000_000_123i64);
        assert_eq!(value["hits"], 7);
        assert_eq!(
            serde_json::from_value::<Candidate>(value).unwrap(),
            candidate
        );
        assert_eq!(Candidate::default().updated_at, 0);
        assert_eq!(Candidate::default().hits, 0);
        assert!(Candidate::default().title.is_empty());
    }

    #[test]
    fn titles_prefer_name_then_latest_valid_index_entry_then_db_title() {
        let home = tempdir().unwrap();
        fs::write(
            home.path().join("session_index.jsonl"),
            concat!(
                "{\"id\":\"indexed\",\"thread_name\":\"Old index title\"}\n",
                "not json\n",
                "{\"id\":\"indexed\",\"thread_name\":\"  \\u202e  \"}\n",
                "{\"id\":\"indexed\",\"thread_name\":\"Latest index title\"}\n",
                "{\"id\":\"indexed\",\"thread_name\":17}\n",
                "{\"id\":\"named\",\"thread_name\":\"Index must lose\"}\n",
                "{\"id\":\"dbonly\",\"thread_name\":\"   \"}\n",
            ),
        )
        .unwrap();
        let db = db_with("id TEXT PRIMARY KEY, name TEXT, title TEXT");
        db.execute_batch(
            "INSERT INTO threads VALUES ('named', 'User chosen name', 'Database title');
             INSERT INTO threads VALUES ('indexed', NULL, 'Database fallback');
             INSERT INTO threads VALUES ('dbonly', '', 'Database title');
             INSERT INTO threads VALUES ('blankname', ' \r\n ', 'Database title');
             INSERT INTO threads VALUES ('untitled', NULL, NULL);",
        )
        .unwrap();
        let wanted = hits(&["named", "indexed", "dbonly", "blankname", "untitled"]);
        let items = list(&db, home.path(), &wanted).unwrap();
        assert_eq!(by_id(&items, "named").title, "User chosen name");
        assert_eq!(by_id(&items, "indexed").title, "Latest index title");
        assert_eq!(by_id(&items, "dbonly").title, "Database title");
        assert_eq!(by_id(&items, "blankname").title, "Database title");
        assert_eq!(by_id(&items, "untitled").title, "");
        assert!(items.iter().all(|c| c.title != c.id));
    }

    #[test]
    fn listing_sorts_by_time_includes_guardian_and_only_returns_positive_hits() {
        let home = tempdir().unwrap();
        let db = db_with(
            "id TEXT PRIMARY KEY, name TEXT, title TEXT, archived INTEGER, \
             cwd TEXT, updated_at_ms INTEGER, updated_at INTEGER",
        );
        db.execute_batch(
            r#"INSERT INTO threads VALUES
                ('z-guardian', 'Guardian review', NULL, 0, 'C:\work\hidden', 9000, 900),
                ('z-renamed', 'Other name', NULL, 0, NULL, 9001, 901),
                ('a-other-subagent', 'Guardian review', NULL, 0, 'C:\work\alpha', 500, 4),
                ('b-windows', 'Windows', NULL, 1, 'C:\work\alpha', NULL, 1700000002),
                ('c-unix', 'Unix', NULL, 0, '/home/me/beta///', 1700000000500, 1700000000),
                ('d-unknown', NULL, NULL, NULL, NULL, NULL, NULL),
                ('e-drive-root', 'Root', NULL, 0, 'C:\', 42, 10),
                ('f-literal', 'Guardian review', NULL, 0, 'C:\work\gamma', 1700000000600, 1700000000),
                ('zero-hit', 'No issue', NULL, 0, NULL, 999999, 0);"#,
        )
        .unwrap();
        let mut wanted = hits(&[
            "z-guardian",
            "z-renamed",
            "a-other-subagent",
            "b-windows",
            "c-unix",
            "e-drive-root",
            "f-literal",
        ]);
        wanted.insert("z-guardian".into(), 2);
        wanted.insert("zero-hit".into(), 0);
        wanted.insert("outside".into(), 4);
        let items = list(&db, home.path(), &wanted).unwrap();
        let ids: Vec<&str> = items.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "b-windows",
                "f-literal",
                "c-unix",
                "z-renamed",
                "z-guardian",
                "a-other-subagent",
                "e-drive-root"
            ]
        );
        assert_eq!(by_id(&items, "z-guardian").hits, 2);
        assert!(items.iter().all(|item| item.hits > 0));
        assert_eq!(by_id(&items, "b-windows").updated_at, 1_700_000_002_000);
        assert_eq!(by_id(&items, "b-windows").project, "alpha");
        assert!(by_id(&items, "b-windows").archived);
        assert_eq!(by_id(&items, "c-unix").updated_at, 1_700_000_000_500);
        assert_eq!(by_id(&items, "c-unix").project, "beta");
        assert!(!by_id(&items, "c-unix").archived);
        assert_eq!(by_id(&items, "a-other-subagent").title, "Guardian review");
        assert_eq!(by_id(&items, "f-literal").title, "Guardian review");
        assert_eq!(by_id(&items, "e-drive-root").project, "");
        assert!(items
            .iter()
            .all(|c| !c.project.contains('/') && !c.project.contains('\\')));
    }

    #[test]
    fn missing_optional_columns_are_treated_as_unknown() {
        let home = tempdir().unwrap();
        let db = db_with("id TEXT PRIMARY KEY, title TEXT, updated_at INTEGER");
        db.execute_batch(
            "INSERT INTO threads VALUES ('first', 'Title', 5);
             INSERT INTO threads VALUES ('second', NULL, NULL);",
        )
        .unwrap();
        let items = list(&db, home.path(), &hits(&["first", "second"])).unwrap();
        assert_eq!(
            items[0],
            Candidate {
                id: "first".into(),
                title: "Title".into(),
                project: String::new(),
                updated_at: 5_000,
                archived: false,
                hits: 1,
            }
        );
        assert_eq!(items[1].id, "second");
        assert_eq!(items[1].title, "");
        assert_eq!(
            (
                items[1].updated_at,
                items[1].project.len(),
                items[1].archived
            ),
            (0, 0, false)
        );

        let db = db_with("id TEXT PRIMARY KEY, name TEXT, updated_at_ms INTEGER");
        db.execute_batch("INSERT INTO threads VALUES ('named', 'Only name', 1234);")
            .unwrap();
        let items = list(&db, home.path(), &hits(&["named"])).unwrap();
        assert_eq!(items[0].title, "Only name");
        assert_eq!(items[0].updated_at, 1234);
        assert_eq!(items[0].project, "");
        assert!(!items[0].archived);
    }

    #[test]
    fn index_is_optional_bounded_and_never_follows_a_link() {
        let home = tempdir().unwrap();
        let db = db_with("id TEXT PRIMARY KEY, name TEXT, title TEXT");
        db.execute_batch("INSERT INTO threads VALUES ('x', NULL, 'Database title');")
            .unwrap();
        let path = home.path().join("session_index.jsonl");
        fs::create_dir(&path).unwrap();
        assert_eq!(
            list(&db, home.path(), &hits(&["x"])).unwrap()[0].title,
            "Database title"
        );
        fs::remove_dir(&path).unwrap();

        #[cfg(unix)]
        {
            let outside = tempdir().unwrap();
            let target = outside.path().join("renamed.jsonl");
            fs::write(
                &target,
                b"{\"id\":\"x\",\"thread_name\":\"Linked title\"}\n",
            )
            .unwrap();
            std::os::unix::fs::symlink(&target, &path).unwrap();
            assert_eq!(
                list(&db, home.path(), &hits(&["x"])).unwrap()[0].title,
                "Database title"
            );
            fs::remove_file(&path).unwrap();
        }

        fs::write(&path, b"{\"id\":\"x\",\"thread_name\":\"Too large\"}\n").unwrap();
        let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(MAX_INDEX_BYTES + 1).unwrap();
        drop(file);
        assert_eq!(
            list(&db, home.path(), &hits(&["x"])).unwrap()[0].title,
            "Database title"
        );
    }
}
