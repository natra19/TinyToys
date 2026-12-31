//! The rows of the Connections tab: their texts, the filter, the sort, the selection and the
//! order hold. Addresses and ports are shown and copied, never logged.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::rc::Rc;
use std::time::Instant;

use tt_core::fold::fold;
use tt_core::perf::{
    Connections, Endpoint, ProcessIdentity, ProcessList, Protocol, Reading, TcpState,
};

use crate::list::HoldState;

mod text;
pub use text::{
    address, address_and_port, address_tip, copy_text, count_word, protocol_text, state_text,
};

pub const NO_UDP_END: &str = "Not available: UDP has no connections.";
pub const NO_OWNER: &str = "Not available: no process owns this connection any more.";
/// The process of a row, from the process snapshot of the same sample.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owner {
    pub identity: ProcessIdentity,
    pub name: Rc<str>,
}

/// One endpoint with its process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub endpoint: Endpoint,
    pub owner: Option<Owner>,
}

/// What a row is across samples. The state and, for TCP, the PID may change under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    protocol: Protocol,
    local: SocketAddr,
    remote: Option<SocketAddr>,
    udp_pid: u32,
}

impl Entry {
    pub fn key(&self) -> Key {
        let e = &self.endpoint;
        Key {
            protocol: e.protocol,
            local: e.local,
            remote: e.remote,
            udp_pid: if e.protocol == Protocol::Udp {
                e.pid
            } else {
                0
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Column {
    Protocol,
    LocalAddress,
    #[default]
    LocalPort,
    RemoteAddress,
    RemotePort,
    State,
    Pid,
    Process,
}

pub const COLUMNS: [Column; 8] = [
    Column::Protocol,
    Column::LocalAddress,
    Column::LocalPort,
    Column::RemoteAddress,
    Column::RemotePort,
    Column::State,
    Column::Pid,
    Column::Process,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sort {
    pub column: Column,
    pub descending: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Self {
            column: Column::LocalPort,
            descending: false,
        }
    }
}

impl Sort {
    /// As on Processes: the same header reverses; a new text column starts ascending and a new
    /// number column descending.
    pub fn chosen(self, column: Column) -> Self {
        let number = matches!(column, Column::LocalPort | Column::RemotePort | Column::Pid);
        let descending = if self.column == column {
            !self.descending
        } else {
            number
        };
        Self { column, descending }
    }
}

/// What the area says instead of rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Loading,
    /// All four tables failed.
    Failed,
    Empty,
    NoMatch,
    Rows,
}

#[derive(Debug, Default)]
pub struct ConnectionList {
    /// The newest tables; `None` until the first read, `Some(Err)` when all of them failed.
    read: Option<Result<Vec<Entry>, ()>>,
    incomplete: bool,
    filter: String,
    listening: bool,
    sort: Sort,
    selection: Option<Key>,
    /// Places of the last rows, for the order hold.
    places: HashMap<Key, usize>,
    pub hold: HoldState,
    shown: Vec<Entry>,
}

impl ConnectionList {
    /// Takes the tables of one sample; names come from its process snapshot.
    pub fn take(&mut self, read: Reading<Connections>, processes: Option<&ProcessList>) {
        let Ok(connections) = read else {
            self.read = Some(Err(()));
            self.incomplete = false;
            return;
        };
        let names: HashMap<u32, Owner> = processes
            .iter()
            .flat_map(|list| &list.processes)
            .filter(|record| record.identity.pid != 0)
            .map(|record| {
                let owner = Owner {
                    identity: record.identity,
                    name: record.name.as_str().into(),
                };
                (record.identity.pid, owner)
            })
            .collect();
        self.incomplete = connections.incomplete;
        let entries = connections.endpoints.into_iter().map(|endpoint| Entry {
            owner: names.get(&endpoint.pid).cloned(),
            endpoint,
        });
        self.read = Some(Ok(entries.collect()));
    }

    /// Forgets a failure, so that a retry shows that it is reading.
    pub fn retrying(&mut self) {
        if matches!(self.read, Some(Err(()))) {
            self.read = None;
        }
    }

    pub fn set_filter(&mut self, text: &str) {
        if self.filter != text {
            text.clone_into(&mut self.filter);
            self.places.clear();
        }
    }

    pub fn filter(&self) -> &str {
        &self.filter
    }

    pub fn set_listening(&mut self, listening: bool) {
        if self.listening != listening {
            self.listening = listening;
            self.places.clear();
        }
    }

    pub fn listening(&self) -> bool {
        self.listening
    }

    pub fn choose_sort(&mut self, column: Column) {
        self.sort = self.sort.chosen(column);
        self.places.clear();
    }

    pub fn sort(&self) -> Sort {
        self.sort
    }

    pub fn select(&mut self, index: usize) {
        self.selection = self.shown.get(index).map(Entry::key);
    }

    pub fn selected_index(&self) -> Option<usize> {
        let wanted = self.selection?;
        self.shown.iter().position(|entry| entry.key() == wanted)
    }

    pub fn selected(&self) -> Option<&Entry> {
        self.selected_index().map(|at| &self.shown[at])
    }

    pub fn shown(&self) -> &[Entry] {
        &self.shown
    }

    pub fn incomplete(&self) -> bool {
        self.incomplete
    }

    pub fn status(&self) -> Status {
        match &self.read {
            None => Status::Loading,
            Some(Err(())) => Status::Failed,
            Some(Ok(all)) if all.is_empty() => Status::Empty,
            Some(Ok(_)) if self.shown.is_empty() => Status::NoMatch,
            Some(Ok(_)) => Status::Rows,
        }
    }

    /// Recomputes the shown rows.
    pub fn rebuild(&mut self, now: Instant) {
        let held = self.hold.holds(now);
        let Some(Ok(all)) = &self.read else {
            self.shown.clear();
            return;
        };
        let needle = Needle::new(&self.filter);
        let mut shown: Vec<Entry> = all
            .iter()
            .filter(|entry| !self.listening || listens(&entry.endpoint))
            .filter(|entry| needle.matches(entry))
            .cloned()
            .collect();
        let sort = self.sort;
        let places = &self.places;
        let place = |entry: &Entry| match held {
            true => places.get(&entry.key()).copied().unwrap_or(usize::MAX),
            false => 0,
        };
        shown.sort_by(|a, b| place(a).cmp(&place(b)).then_with(|| compare(sort, a, b)));
        self.places = shown.iter().map(Entry::key).zip(0..).collect();
        self.shown = shown;
    }
}

/// TCP listeners and every UDP endpoint.
fn listens(endpoint: &Endpoint) -> bool {
    endpoint.protocol == Protocol::Udp || endpoint.state == Some(TcpState::Listening)
}

enum Needle {
    Everything,
    /// Digits only: a port or PID that equals the number.
    Number(Option<u32>),
    Text(String),
}

impl Needle {
    fn new(filter: &str) -> Self {
        let text = filter.trim();
        if text.is_empty() {
            Self::Everything
        } else if text.bytes().all(|b| b.is_ascii_digit()) {
            Self::Number(text.parse().ok())
        } else {
            Self::Text(fold(text))
        }
    }

    fn matches(&self, entry: &Entry) -> bool {
        let e = &entry.endpoint;
        match self {
            Self::Everything => true,
            Self::Number(None) => false,
            Self::Number(Some(number)) => {
                u32::from(e.local.port()) == *number
                    || e.remote.is_some_and(|r| u32::from(r.port()) == *number)
                    || e.pid == *number
            }
            Self::Text(text) => {
                let name = entry
                    .owner
                    .as_ref()
                    .is_some_and(|o| fold(&o.name).contains(text));
                name || fold(&address(e.local)).contains(text)
                    || e.remote.is_some_and(|r| fold(&address(r)).contains(text))
            }
        }
    }
}

/// Missing values go last in both directions; ties go by protocol, address and PID.
fn compare(sort: Sort, a: &Entry, b: &Entry) -> Ordering {
    fn by<T: Ord>(a: Option<T>, b: Option<T>, descending: bool) -> Ordering {
        match (a, b) {
            (Some(a), Some(b)) if descending => b.cmp(&a),
            (Some(a), Some(b)) => a.cmp(&b),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }
    }
    let (x, y, d) = (&a.endpoint, &b.endpoint, sort.descending);
    let ip = |s: SocketAddr| (s.ip(), s.port());
    let primary = match sort.column {
        Column::Protocol => by(Some(x.protocol), Some(y.protocol), d),
        Column::LocalAddress => by(Some(x.local.ip()), Some(y.local.ip()), d),
        Column::LocalPort => by(Some(x.local.port()), Some(y.local.port()), d),
        Column::RemoteAddress => by(x.remote.map(|r| r.ip()), y.remote.map(|r| r.ip()), d),
        Column::RemotePort => by(x.remote.map(|r| r.port()), y.remote.map(|r| r.port()), d),
        Column::State => by(x.state.map(state_text), y.state.map(state_text), d),
        Column::Pid => by(Some(x.pid), Some(y.pid), d),
        Column::Process => {
            let name = |e: &Entry| e.owner.as_ref().map(|o| fold(&o.name));
            by(name(a), name(b), d)
        }
    };
    primary
        .then_with(|| x.protocol.cmp(&y.protocol))
        .then_with(|| x.local.ip().cmp(&y.local.ip()))
        .then_with(|| x.pid.cmp(&y.pid))
        .then_with(|| x.local.port().cmp(&y.local.port()))
        .then_with(|| x.remote.map(ip).cmp(&y.remote.map(ip)))
}

#[cfg(test)]
mod tests;
