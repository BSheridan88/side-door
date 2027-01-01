//! Doors and boxes, in one SQLite file.
//!
//! Each call either happens completely or not at all, and is safely on disk when
//! it returns. Days are whole days since 1970, and the caller says which it is.

use std::{fs, path::Path};

use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use sha2::{Digest, Sha256};

use crate::{Door, Error, Pass, BOX, BOX_DAYS, DOOR_DAYS, MAX_KEYS, MAX_WAITING};

/// A fingerprint. Nothing can be worked back from it, because everything that
/// gets one is random and long.
pub type Print = [u8; 32];

/// The layout of the file.
const LAYOUT: u32 = 1;

/// Boxes are kept in order of door, not arrival. One shared count would show
/// which doors were busy together.
const TABLES: &str = "
    CREATE TABLE doors (
        door BLOB PRIMARY KEY,
        owner BLOB NOT NULL,
        guest BLOB,
        let_in INTEGER NOT NULL DEFAULT 0,
        owner_missed INTEGER NOT NULL DEFAULT 0,
        guest_missed INTEGER NOT NULL DEFAULT 0,
        used INTEGER NOT NULL,
        keys BLOB
    ) STRICT, WITHOUT ROWID;
    CREATE TABLE boxes (
        door BLOB NOT NULL,
        reader INTEGER NOT NULL,
        number INTEGER NOT NULL,
        print BLOB NOT NULL,
        day INTEGER NOT NULL,
        box BLOB NOT NULL,
        PRIMARY KEY (door, reader, number)
    ) STRICT, WITHOUT ROWID;
";

pub struct Store {
    db: Connection,
    /// No new doors once the file holds this many bytes.
    limit: u64,
    /// The day old things were last swept away.
    swept: Option<u32>,
}

/// What's waiting for one side.
pub struct Waiting {
    /// Oldest first.
    pub boxes: Vec<WaitingBox>,
    /// Some boxes were deleted unread. Said every time, until it's confirmed.
    pub expired: bool,
}

pub struct WaitingBox {
    /// What to confirm it by.
    pub print: Print,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Owner = 0,
    Guest = 1,
}

/// A door that exists, and who's asking.
struct Found {
    side: Side,
    knocked: bool,
    let_in: bool,
}

impl Store {
    /// Opens the file, or makes it. Also sweeps, and clears anything a crash
    /// left behind. Only one relay can have the file open.
    pub fn open(file: &Path, limit: u64, today: u32) -> Result<Self, Error> {
        make_private(file)?;
        let mut db = Connection::open(file)?;
        db.busy_timeout(std::time::Duration::ZERO)?;
        db.pragma_update(None, "locking_mode", "EXCLUSIVE")?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "FULL")?;
        db.pragma_update(None, "secure_delete", "ON")?;
        db.pragma_update(None, "temp_store", "MEMORY")?;

        let step = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        match step.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))? {
            0 => {
                step.execute_batch(TABLES)?;
                step.pragma_update(None, "user_version", LAYOUT)?;
            }
            LAYOUT => {}
            _ => return Err(Error::Failed),
        }
        step.commit()?;

        let mut store = Store { db, limit, swept: None };
        store.tidy(today)?;
        Ok(store)
    }

    /// Reserves a door. Making the same one again is fine until someone knocks.
    pub fn make(&mut self, door: &Door, owner: &Pass, keys: &[u8], today: u32) -> Result<(), Error> {
        if keys.is_empty() || keys.len() > MAX_KEYS {
            return Err(Error::BadSize);
        }
        let limit = self.limit;
        let (door, owner) = (door_print(door), pass_print(door, owner));
        self.change(|db| {
            let there = db
                .prepare("SELECT owner = ?2 AND keys IS ?3 FROM doors WHERE door = ?1")?
                .query_row(params![door, owner, keys], |row| row.get(0))
                .optional()?;
            match there {
                Some(true) => return Ok(()),
                Some(false) => return Err(Error::Gone),
                None if bytes_used(db)? >= limit => return Err(Error::NoRoom),
                None => {}
            }
            db.prepare("INSERT INTO doors (door, owner, used, keys) VALUES (?1, ?2, ?3, ?4)")?
                .execute(params![door, owner, today, keys])?;
            Ok(())
        })
    }

    /// The owner's public keys, until someone knocks.
    pub fn keys(&mut self, door: &Door) -> Result<Vec<u8>, Error> {
        self.db
            .prepare("SELECT keys FROM doors WHERE door = ?1")?
            .query_row([door_print(door)], |row| row.get::<_, Option<Vec<u8>>>(0))
            .optional()?
            .flatten()
            .ok_or(Error::Gone)
    }

    /// Takes the door for this guest, leaves their first box, and deletes the
    /// public keys. Only the first knock counts. The same one again is fine.
    pub fn knock(&mut self, door: &Door, guest: &Pass, knock: &[u8], today: u32) -> Result<(), Error> {
        right_size(knock)?;
        let (pass, print) = (pass_print(door, guest), box_print(door, knock));
        let door = door_print(door);
        self.change(|db| {
            let taken = db
                .prepare(
                    "UPDATE doors SET guest = ?2, keys = NULL, used = ?3
                     WHERE door = ?1 AND guest IS NULL AND owner != ?2",
                )?
                .execute(params![door, pass, today])?;
            if taken == 1 {
                return leave(db, &door, Side::Owner, &print, knock, today);
            }
            // A repeat is from the same guest, and is the box that's waiting,
            // unless the owner already has it.
            if find(db, &door, &pass)?.side != Side::Guest {
                return Err(Error::Gone);
            }
            let first = db
                .prepare(
                    "SELECT print FROM boxes WHERE door = ?1 AND reader = ?2 ORDER BY number LIMIT 1",
                )?
                .query_row(params![door, Side::Owner as u8], |row| row.get::<_, Print>(0))
                .optional()?;
            match first {
                Some(first) if first != print => Err(Error::Gone),
                _ => Ok(()),
            }
        })
    }

    /// Throws out a junk knock and puts the public keys back, so the real guest
    /// can still knock. `junk` is the print of the knock to throw out. If another
    /// one has come since, that one stays.
    pub fn reopen(
        &mut self,
        door: &Door,
        owner: &Pass,
        keys: &[u8],
        junk: &Print,
        today: u32,
    ) -> Result<(), Error> {
        if keys.is_empty() || keys.len() > MAX_KEYS {
            return Err(Error::BadSize);
        }
        let (door, owner) = (door_print(door), pass_print(door, owner));
        self.change(|db| {
            let found = find(db, &door, &owner)?;
            if found.side != Side::Owner || found.let_in {
                return Err(Error::Gone);
            }
            if !found.knocked {
                return Ok(());
            }
            let another: bool = db
                .prepare(
                    "SELECT COUNT(*) > 0 AND SUM(print = ?2) = 0 FROM boxes WHERE door = ?1",
                )?
                .query_row(params![door, junk], |row| Ok(row.get::<_, Option<bool>>(0)?.unwrap_or(false)))?;
            if another {
                return Ok(());
            }
            db.prepare("DELETE FROM boxes WHERE door = ?1")?.execute([door])?;
            db.prepare(
                "UPDATE doors SET guest = NULL, owner_missed = 0, guest_missed = 0, keys = ?2, used = ?3
                 WHERE door = ?1",
            )?
            .execute(params![door, keys, today])?;
            Ok(())
        })
    }

    /// Lets the guest in and leaves them the answer, in one step.
    pub fn approve(&mut self, door: &Door, owner: &Pass, answer: &[u8], today: u32) -> Result<(), Error> {
        right_size(answer)?;
        let (pass, print) = (pass_print(door, owner), box_print(door, answer));
        let door = door_print(door);
        self.change(|db| {
            let found = find(db, &door, &pass)?;
            if found.side != Side::Owner {
                return Err(Error::Gone);
            }
            if !found.knocked {
                return Err(Error::NotYet);
            }
            db.prepare("UPDATE doors SET let_in = 1, used = ?2 WHERE door = ?1")?
                .execute(params![door, today])?;
            leave(db, &door, Side::Guest, &print, answer, today)
        })
    }

    /// Leaves a box for the other side. A box that's already waiting is kept once.
    pub fn send(&mut self, door: &Door, pass: &Pass, locked: &[u8], today: u32) -> Result<(), Error> {
        right_size(locked)?;
        let (pass, print) = (pass_print(door, pass), box_print(door, locked));
        let door = door_print(door);
        self.change(|db| {
            let found = find(db, &door, &pass)?;
            if !found.let_in {
                return Err(Error::NotYet);
            }
            let reader = match found.side {
                Side::Owner => Side::Guest,
                Side::Guest => Side::Owner,
            };
            leave(db, &door, reader, &print, locked, today)?;
            db.prepare("UPDATE doors SET used = ?2 WHERE door = ?1 AND used != ?2")?
                .execute(params![door, today])?;
            Ok(())
        })
    }

    /// What's waiting for this side. Nothing goes until it's confirmed.
    pub fn collect(&mut self, door: &Door, pass: &Pass) -> Result<Waiting, Error> {
        let pass = pass_print(door, pass);
        let door = door_print(door);
        let db = self.db.transaction()?;
        let side = find(&db, &door, &pass)?.side;
        let expired = db
            .prepare("SELECT iif(?2 = 0, owner_missed, guest_missed) FROM doors WHERE door = ?1")?
            .query_row(params![door, side as u8], |row| row.get(0))?;
        let boxes = db
            .prepare(
                "SELECT print, box FROM boxes WHERE door = ?1 AND reader = ?2 ORDER BY number",
            )?
            .query_map(params![door, side as u8], |row| {
                Ok(WaitingBox { print: row.get(0)?, bytes: row.get(1)? })
            })?
            .collect::<Result<_, _>>()?;
        Ok(Waiting { boxes, expired })
    }

    /// Deletes boxes this side has saved. `told` means it also knows that some
    /// expired. Boxes that are already gone are skipped.
    pub fn confirm(&mut self, door: &Door, pass: &Pass, saved: &[Print], told: bool) -> Result<(), Error> {
        let pass = pass_print(door, pass);
        let door = door_print(door);
        self.change(|db| {
            let side = find(db, &door, &pass)?.side;
            let mut delete = db
                .prepare("DELETE FROM boxes WHERE door = ?1 AND reader = ?2 AND print = ?3")?;
            for print in saved {
                delete.execute(params![door, side as u8, print])?;
            }
            if told {
                db.prepare(match side {
                    Side::Owner => "UPDATE doors SET owner_missed = 0 WHERE door = ?1",
                    Side::Guest => "UPDATE doors SET guest_missed = 0 WHERE door = ?1",
                })?
                .execute([door])?;
            }
            Ok(())
        })
    }

    /// Shuts a door and deletes everything behind it.
    pub fn close(&mut self, door: &Door, owner: &Pass) -> Result<(), Error> {
        let pass = pass_print(door, owner);
        let door = door_print(door);
        self.change(|db| {
            if find(db, &door, &pass)?.side != Side::Owner {
                return Err(Error::Gone);
            }
            db.prepare("DELETE FROM boxes WHERE door = ?1")?.execute([door])?;
            db.prepare("DELETE FROM doors WHERE door = ?1")?.execute([door])?;
            Ok(())
        })
    }

    /// Deletes what's too old, then empties the database's log, which still holds
    /// boxes that were deleted. Run this at least once a minute.
    pub fn tidy(&mut self, today: u32) -> Result<(), Error> {
        if self.swept != Some(today) {
            self.change(|db| sweep(db, today))?;
            self.swept = Some(today);
        }
        let busy: bool = self.db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?;
        if busy { Err(Error::Failed) } else { Ok(()) }
    }

    /// Runs one change. An error undoes all of it.
    fn change<T>(&mut self, work: impl FnOnce(&Transaction) -> Result<T, Error>) -> Result<T, Error> {
        let db = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let done = work(&db)?;
        db.commit()?;
        Ok(done)
    }
}

// The database's own message could name what was being saved, so it's dropped.
impl From<rusqlite::Error> for Error {
    fn from(_: rusqlite::Error) -> Self {
        Error::Failed
    }
}

fn find(db: &Connection, door: &Print, pass: &Print) -> Result<Found, Error> {
    db.prepare(
        "SELECT owner = ?2, guest IS NOT NULL, let_in FROM doors
         WHERE door = ?1 AND (owner = ?2 OR guest = ?2)",
    )?
    .query_row(params![door, pass], |row| {
        let side = if row.get(0)? { Side::Owner } else { Side::Guest };
        Ok(Found { side, knocked: row.get(1)?, let_in: row.get(2)? })
    })
    .optional()?
    .ok_or(Error::Gone)
}

fn leave(
    db: &Connection,
    door: &Print,
    reader: Side,
    print: &Print,
    locked: &[u8],
    today: u32,
) -> Result<(), Error> {
    let (waiting, last, there): (u32, i64, bool) = db
        .prepare(
            "SELECT COUNT(*), ifnull(MAX(number), 0), ifnull(MAX(print = ?3), 0)
             FROM boxes WHERE door = ?1 AND reader = ?2",
        )?
        .query_row(params![door, reader as u8, print], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?;
    if there {
        return Ok(());
    }
    if waiting >= MAX_WAITING {
        return Err(Error::Full);
    }
    db.prepare(
        "INSERT INTO boxes (door, reader, number, print, day, box) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?
    .execute(params![door, reader as u8, last + 1, print, today, locked])?;
    Ok(())
}

fn sweep(db: &Connection, today: u32) -> Result<(), Error> {
    let old_box = i64::from(today) - i64::from(BOX_DAYS);
    let old_door = i64::from(today) - i64::from(DOOR_DAYS);
    db.execute(
        "UPDATE doors SET owner_missed = 1
         WHERE door IN (SELECT door FROM boxes WHERE reader = 0 AND day <= ?1)",
        [old_box],
    )?;
    db.execute(
        "UPDATE doors SET guest_missed = 1
         WHERE door IN (SELECT door FROM boxes WHERE reader = 1 AND day <= ?1)",
        [old_box],
    )?;
    db.execute(
        "DELETE FROM boxes WHERE day <= ?1 OR door IN (SELECT door FROM doors WHERE used <= ?2)",
        [old_box, old_door],
    )?;
    db.execute("DELETE FROM doors WHERE used <= ?1", [old_door])?;
    Ok(())
}

/// Room that deleted boxes gave back counts as free.
fn bytes_used(db: &Connection) -> Result<u64, Error> {
    let number = |name| db.pragma_query_value(None, name, |row| row.get::<_, i64>(0));
    let used = (number("page_count")? - number("freelist_count")?) * number("page_size")?;
    u64::try_from(used).or(Err(Error::Failed))
}

fn right_size(locked: &[u8]) -> Result<(), Error> {
    if locked.len() == BOX { Ok(()) } else { Err(Error::BadSize) }
}

fn door_print(door: &Door) -> Print {
    print(b"Side Door relay door", &[door])
}

/// Covers the door too, so the same pass key or box on two doors doesn't show.
fn pass_print(door: &Door, pass: &Pass) -> Print {
    print(b"Side Door relay pass", &[door, pass])
}

fn box_print(door: &Door, locked: &[u8]) -> Print {
    print(b"Side Door relay box.", &[door, locked])
}

/// The labels are all one length, so no two kinds can ever match.
fn print(label: &[u8; 20], parts: &[&[u8]]) -> Print {
    let mut hash = Sha256::new();
    hash.update(label);
    parts.iter().for_each(|part| hash.update(part));
    hash.finalize().into()
}

/// Makes the file so that only this user can read it. The log copies that.
fn make_private(file: &Path) -> Result<(), Error> {
    let mut options = fs::OpenOptions::new();
    options.append(true).create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(file).map(drop).or(Err(Error::Failed))
}
