use crate::config::Config;
use anyhow::{Context, Result};
use duckdb::Connection;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Condvar, Mutex,
};

thread_local! {
    /// A transaction is open on the writer connection, by this thread (the writer is used by one thread at a time,
    /// and DuckDB does not tell whether a transaction is open).
    static OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn in_transaction<T>(
    begin: impl FnOnce() -> Result<()>,
    end: impl FnOnce(bool) -> Result<()>,
    f: impl FnOnce() -> Result<T>,
) -> Result<T> {
    if OPEN.get() {
        return f();
    }
    begin()?;
    OPEN.set(true);
    let res = f();
    OPEN.set(false);
    end(res.is_ok())?;
    res
}

/// Runs `f` in a transaction: its own, or the one already open, that it then joins (a transform pass is one
/// transaction, see `Db::transaction`). An error rolls back the transaction it opened; inside another one, it leaves
/// the rollback to whoever opened it.
pub fn transaction<T>(conn: &Connection, f: impl FnOnce() -> Result<T>) -> Result<T> {
    in_transaction(
        || Ok(conn.execute_batch("BEGIN")?),
        |ok| Ok(conn.execute_batch(if ok { "COMMIT" } else { "ROLLBACK" })?),
        f,
    )
}

/// Single DuckDB connection shared by collect, transform and serve (one writer per file).
#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
    writes: Arc<AtomicU64>,
}

impl Db {
    pub fn open(cfg: &Config) -> Result<Self> {
        // DuckDB locks the file: a second process (a collector already running on this directory) is refused here.
        let conn = Connection::open(cfg.db_path()).with_context(|| {
            format!(
                "opening {} (is another pinkward process using this data directory?)",
                cfg.db_path().display()
            )
        })?;
        crate::keys::install(&conn)?;
        Ok(Self::from_connection(conn))
    }

    pub fn from_connection(conn: Connection) -> Self {
        Db {
            conn: Arc::new(Mutex::new(conn)),
            writes: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Runs `f`, which may call `write` many times, in one transaction of the writer connection. The data version
    /// moves once, on a successful COMMIT: a rolled back transaction changed nothing readers can see.
    pub fn transaction<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let opens = !OPEN.get();
        let out = in_transaction(
            || {
                Ok(self
                    .conn
                    .lock()
                    .expect("db mutex poisoned")
                    .execute_batch("BEGIN")?)
            },
            |ok| {
                let conn = self.conn.lock().expect("db mutex poisoned");
                Ok(conn.execute_batch(if ok { "COMMIT" } else { "ROLLBACK" })?)
            },
            f,
        )?;
        if opens {
            self.writes.fetch_add(1, Ordering::Release);
        }
        Ok(out)
    }

    /// Runs a read on the writer connection; does not move the data version (the API's ETag and answer cache).
    pub fn read<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        f(&conn)
    }

    /// Runs `f`, which may change data, on the writer connection. Inside a transaction it leaves the data version
    /// to the COMMIT; outside one it bumps it now.
    pub fn write<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let in_tx = OPEN.get();
        let conn = self.conn.lock().expect("db mutex poisoned");
        let out = f(&conn);
        if !in_tx {
            self.writes.fetch_add(1, Ordering::Release);
        }
        out
    }

    /// Writes the collector's bookkeeping (`_state_*`, `_forgotten`): the API reads none of it, so the data version
    /// stays (the models built from it change at the next pass, which moves it).
    pub fn state<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        self.read(f)
    }

    /// Runs a read on the blocking pool: the writer mutex may be held by a long transform pass, and waiting for it
    /// on a tokio worker would stall the API and the other tasks of the same process.
    pub async fn read_async<T, F>(&self, f: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<T> + Send + 'static,
    {
        let db = self.clone();
        tokio::task::spawn_blocking(move || db.read(f)).await?
    }

    /// `state` on the blocking pool: see `read_async`.
    pub async fn state_async<T, F>(&self, f: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<T> + Send + 'static,
    {
        let db = self.clone();
        tokio::task::spawn_blocking(move || db.state(f)).await?
    }
}

/// Points DuckDB's spill at `dir`. DuckDB refuses to set it again once a query has used it, even to the same path:
/// `run` keeps its connection from one pass to the next.
pub fn spill_to(conn: &Connection, dir: &std::path::Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let current: String =
        conn.query_row("SELECT current_setting('temp_directory')", [], |r| r.get(0))?;
    if std::path::Path::new(&current) != dir {
        conn.execute_batch(&format!("SET temp_directory = {}", crate::sql::path(dir)))?;
    }
    Ok(())
}

/// A connection of the API, cloned from `conn`. The API ranks a few averages in a reference of thousands of rows
/// (`ASOF JOIN`): DuckDB would make that small join a nested loop over every pair, 1.5 times slower than the sort.
pub fn reader(conn: &Connection) -> Result<Connection> {
    let c = conn.try_clone()?;
    c.execute_batch("SET asof_loop_join_threshold = 0")?;
    Ok(c)
}

/// Read-only connections cloned from the writer's: they share its database, so an API request never queues behind
/// the lock the transform holds, and a pass in progress shows readers its last committed state.
pub struct Readers {
    free: Mutex<Vec<Connection>>,
    ready: Condvar,
    writes: Arc<AtomicU64>,
}

impl Readers {
    pub fn new(db: &Db, n: usize) -> Result<Arc<Self>> {
        let conns = (0..n.max(1))
            .map(|_| db.read(reader))
            .collect::<Result<Vec<_>>>()?;
        Ok(Arc::new(Readers {
            free: Mutex::new(conns),
            ready: Condvar::new(),
            writes: db.writes.clone(),
        }))
    }

    /// Changes whenever the writer connection has been used since a reader last looked.
    pub fn data_version(&self) -> u64 {
        self.writes.load(Ordering::Acquire)
    }

    pub fn with<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let mut free = self.free.lock().expect("readers poisoned");
        let conn = loop {
            match free.pop() {
                Some(c) => break c,
                None => free = self.ready.wait(free).expect("readers poisoned"),
            }
        };
        drop(free);
        let guard = Lease {
            readers: self,
            conn: Some(conn),
        };
        f(guard.conn.as_ref().expect("leased"))
    }
}

/// Gives the connection back even when the request panics.
struct Lease<'a> {
    readers: &'a Readers,
    conn: Option<Connection>,
}

impl Drop for Lease<'_> {
    fn drop(&mut self) {
        if let Some(c) = self.conn.take() {
            self.readers.free.lock().expect("readers poisoned").push(c);
            self.readers.ready.notify_one();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_state_and_rolled_back_transactions_do_not_move_the_data_version() {
        let db = Db::from_connection(Connection::open_in_memory().unwrap());
        let readers = Readers::new(&db, 1).unwrap();
        let v0 = readers.data_version();
        db.read(|c| Ok(c.query_row("SELECT 1", [], |r| r.get::<_, i32>(0))?))
            .unwrap();
        assert_eq!(readers.data_version(), v0);
        db.state(|c| {
            c.execute_batch("CREATE TABLE _state_t(x INTEGER)")?;
            Ok(())
        })
        .unwrap();
        assert_eq!(readers.data_version(), v0);
        db.write(|c| {
            c.execute_batch("CREATE TABLE t(x INTEGER)")?;
            Ok(())
        })
        .unwrap();
        let v1 = readers.data_version();
        assert_ne!(v1, v0);
        db.transaction(|| {
            db.write(|c| {
                c.execute_batch("INSERT INTO t VALUES (1)")?;
                Ok(())
            })
        })
        .unwrap();
        assert_eq!(readers.data_version(), v1 + 1);
        let v2 = readers.data_version();
        let err = db
            .transaction(|| -> Result<()> {
                db.write(|c| {
                    c.execute_batch("INSERT INTO t VALUES (2)")?;
                    Ok(())
                })?;
                anyhow::bail!("rollback")
            })
            .unwrap_err();
        assert_eq!(err.to_string(), "rollback");
        assert_eq!(readers.data_version(), v2);
    }
}
