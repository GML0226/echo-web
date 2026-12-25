//! 「待庆祝」列表：daemon 解锁成就后追加进 `meta["achievements.celebrate"]`（JSON 数组，成就 id），
//! UI 下次打开时读出来播放波波庆祝动画，播完调用 [`clear_pending_celebrations`]（需要读写连接 `Db::open`）。
//!
//! 删除全部数据时随其余 meta 一起清掉。

use rusqlite::{Connection, OptionalExtension};

use super::{AchievementDef, find};
use crate::Db;
use crate::db::Result;

/// meta 里保存待庆祝列表的键。
pub const META_CELEBRATE: &str = "achievements.celebrate";

fn read_ids(conn: &Connection) -> Result<Vec<String>> {
    let v: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = ?1",
            [META_CELEBRATE],
            |r| r.get(0),
        )
        .optional()?;
    Ok(v.and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default())
}

/// 追加刚解锁的成就（去重，保持解锁顺序）。
pub fn push_pending_celebrations(db: &Db, ids: &[&str]) -> Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let mut list = read_ids(db.conn())?;
    for id in ids {
        if !list.iter().any(|x| x == id) {
            list.push((*id).to_string());
        }
    }
    let json = serde_json::to_string(&list).unwrap_or_default();
    db.meta_set(META_CELEBRATE, &json)
}

/// 待庆祝的成就（按解锁顺序；未知 id 忽略）。只读连接也能用。
pub fn pending_celebrations(conn: &Connection) -> Result<Vec<&'static AchievementDef>> {
    Ok(read_ids(conn)?.iter().filter_map(|id| find(id)).collect())
}

/// 庆祝动画播完后清空。
pub fn clear_pending_celebrations(db: &Db) -> Result<()> {
    db.conn()
        .execute("DELETE FROM meta WHERE key = ?1", [META_CELEBRATE])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_read_clear() {
        let db = Db::open_in_memory().unwrap();
        assert!(pending_celebrations(db.conn()).unwrap().is_empty());
        push_pending_celebrations(&db, &["first_echo"]).unwrap();
        push_pending_celebrations(&db, &["keys_10k", "first_echo", "no_such_id"]).unwrap();
        let ids: Vec<&str> = pending_celebrations(db.conn())
            .unwrap()
            .iter()
            .map(|d| d.id)
            .collect();
        assert_eq!(ids, ["first_echo", "keys_10k"]);
        clear_pending_celebrations(&db).unwrap();
        assert!(pending_celebrations(db.conn()).unwrap().is_empty());
        // 清空后再清不报错
        clear_pending_celebrations(&db).unwrap();
    }

    #[test]
    fn corrupt_value_reads_as_empty() {
        let db = Db::open_in_memory().unwrap();
        db.meta_set(META_CELEBRATE, "not json").unwrap();
        assert!(pending_celebrations(db.conn()).unwrap().is_empty());
        push_pending_celebrations(&db, &["flow"]).unwrap();
        assert_eq!(pending_celebrations(db.conn()).unwrap().len(), 1);
    }
}
