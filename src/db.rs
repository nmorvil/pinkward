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

    /// Runs `f`, which may call `with` many times, in one transaction of the writer connection.
    pub fn transaction<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        in_transaction(
            || self.with(|c| Ok(c.execute_batch("BEGIN")?)),
            |ok| self.with(|c| Ok(c.execute_batch(if ok { "COMMIT" } else { "ROLLBACK" })?)),
            f,
        )
    }

    pub fn with<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let out = f(&conn);
        self.writes.fetch_add(1, Ordering::Release);
        out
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
            .map(|_| db.with(reader))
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
