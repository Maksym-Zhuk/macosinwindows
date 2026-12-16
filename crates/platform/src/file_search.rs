//! Files in the Windows Search index.
//!
//! `ISearchQueryHelper` turns what the user typed into the index's SQL, and the
//! rows are read through OLE DB, as Windows' documentation shows. One thread
//! does both; of the queries waiting only the latest is run.

use std::mem::offset_of;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use windows::Win32::System::Com::{
    CLSCTX_ALL, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree,
};
use windows::Win32::System::Search::{
    CSearchManager, DBBINDING, HACCESSOR, IAccessor, ICommandText, IDBCreateCommand,
    IDBCreateSession, IDBInitialize, IDataInitialize, IRowset, ISearchManager, MSDAINITIALIZE,
};
use windows::core::{GUID, HSTRING, Interface, PWSTR, w};

/// The default command dialect of an OLE DB provider.
const DBGUID_DEFAULT: GUID = GUID::from_u128(0xc8b521fb_5cf3_11ce_ade5_00aa0044773d);
const DBACCESSOR_ROWDATA: u32 = 2;
/// Value, length and status of a column are all wanted.
const DBPART_ALL: u32 = 1 | 2 | 4;
const DBTYPE_WSTR: u16 = 130;
const DBSTATUS_OK: u32 = 0;
const DBSTATUS_TRUNCATED: u32 = 4;
/// Shorter queries match nearly everything.
const SHORTEST: usize = 2;

/// A file or folder found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// Where it is on disk.
    pub path: PathBuf,
    pub name: String,
    /// The path as Explorer writes it, with translated folder names.
    pub shown: String,
}

/// The path on disk of an item's address in the index, such as
/// `file:C:/Users/x/a.txt`.
fn disk_path(url: &str) -> Option<PathBuf> {
    let path = url.strip_prefix("file:")?.trim_start_matches('/');
    let path = path.replace('/', "\\");
    (path.as_bytes().get(1) == Some(&b':')).then(|| path.into())
}

/// Where one row is put.
#[repr(C)]
struct Row {
    url_status: u32,
    name_status: u32,
    shown_status: u32,
    url_length: usize,
    name_length: usize,
    shown_length: usize,
    url: [u16; 1024],
    name: [u16; 512],
    shown: [u16; 1024],
}

static QUERIES: OnceLock<Sender<(String, usize)>> = OnceLock::new();

/// Starts the search thread. `publish` gets each answer together with its
/// query and returning `false` stops the publishing. Only the first call has an
/// effect.
pub fn start(publish: impl FnMut(String, Vec<Hit>) -> bool + Send + 'static) {
    let (sender, receiver) = mpsc::channel();
    if QUERIES.set(sender).is_err() {
        return;
    }
    let spawned = thread::Builder::new()
        .name("file-search".into())
        .spawn(move || run(receiver, publish));
    if let Err(error) = spawned {
        tracing::error!(%error, "cannot start the file search");
    }
}

/// Asks for at most `limit` files matching the query.
pub fn search(query: String, limit: usize) {
    if let Some(sender) = QUERIES.get() {
        // Fails only while shutting down.
        let _ = sender.send((query, limit));
    }
}

fn run(queries: Receiver<(String, usize)>, mut publish: impl FnMut(String, Vec<Hit>) -> bool) {
    // SAFETY: this thread lives as long as the process.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut failing = false;
    while let Ok(mut latest) = queries.recv() {
        while let Ok(newer) = queries.try_recv() {
            latest = newer;
        }
        let (query, limit) = latest;
        let hits = match find(&query, limit) {
            Ok(hits) => {
                failing = false;
                hits
            }
            Err(error) => {
                if !failing {
                    tracing::warn!(%error, "cannot search the files");
                }
                failing = true;
                Vec::new()
            }
        };
        if !publish(query, hits) {
            return;
        }
    }
}

/// Copies and frees a string the system allocated.
fn take(text: PWSTR) -> HSTRING {
    // SAFETY: a zero-terminated string from COM, read once and then freed.
    unsafe {
        let copy = HSTRING::from_wide(text.as_wide());
        CoTaskMemFree(Some(text.0 as *const _));
        copy
    }
}

/// The index's connection string and the SQL for the query.
///
/// # Safety
/// COM is initialised on this thread.
unsafe fn statement(query: &str, limit: usize) -> windows::core::Result<(HSTRING, HSTRING)> {
    // SAFETY: the caller's guarantee; returned strings are freed by `take`.
    unsafe {
        let manager: ISearchManager = CoCreateInstance(&CSearchManager, None, CLSCTX_ALL)?;
        let helper = manager.GetCatalog(w!("SystemIndex"))?.GetQueryHelper()?;
        helper.SetQuerySelectColumns(w!(
            "System.ItemUrl, System.FileName, System.ItemPathDisplay"
        ))?;
        // Files and folders, not mail or browser history.
        helper.SetQueryWhereRestrictions(w!("AND scope='file:'"))?;
        helper.SetQueryMaxResults(limit as i32)?;
        let connection = take(helper.ConnectionString()?);
        let sql = take(helper.GenerateSQLFromUserQuery(&HSTRING::from(query))?);
        Ok((connection, sql))
    }
}

fn binding(ordinal: usize, value: usize, length: usize, status: usize, size: usize) -> DBBINDING {
    DBBINDING {
        iOrdinal: ordinal,
        obValue: value,
        obLength: length,
        obStatus: status,
        dwPart: DBPART_ALL,
        cbMaxLen: size,
        wType: DBTYPE_WSTR,
        ..Default::default()
    }
}

fn text(buffer: &[u16], status: u32, bytes: usize) -> Option<String> {
    if status != DBSTATUS_OK && status != DBSTATUS_TRUNCATED {
        return None;
    }
    let length = (bytes / 2).min(buffer.len());
    let text = &buffer[..length];
    let end = text.iter().position(|&unit| unit == 0).unwrap_or(length);
    Some(String::from_utf16_lossy(&text[..end])).filter(|text| !text.is_empty())
}

/// Runs a query. Blocks; COM must be initialised on the calling thread.
pub(crate) fn find(query: &str, limit: usize) -> windows::core::Result<Vec<Hit>> {
    if query.trim().chars().count() < SHORTEST || limit == 0 {
        return Ok(Vec::new());
    }
    // SAFETY: COM is initialised by the caller; every out pointer is valid, the
    // row buffer matches the bindings and each row handle is released.
    unsafe {
        let (connection, sql) = statement(query, limit)?;

        let data: IDataInitialize = CoCreateInstance(&MSDAINITIALIZE, None, CLSCTX_INPROC_SERVER)?;
        let mut source = None;
        data.GetDataSource(
            None,
            CLSCTX_INPROC_SERVER.0,
            &connection,
            &IDBInitialize::IID,
            &mut source,
        )?;
        let Some(source) = source else {
            return Ok(Vec::new());
        };
        let source: IDBInitialize = source.cast()?;
        source.Initialize()?;
        let session = source
            .cast::<IDBCreateSession>()?
            .CreateSession(None, &IDBCreateCommand::IID)?;
        let command: ICommandText = session
            .cast::<IDBCreateCommand>()?
            .CreateCommand(None, &ICommandText::IID)?
            .cast()?;
        command.SetCommandText(&DBGUID_DEFAULT, &sql)?;
        let mut rows = None;
        command.Execute(None, &IRowset::IID, None, None, Some(&mut rows))?;
        let Some(rows) = rows else {
            return Ok(Vec::new());
        };
        let rows: IRowset = rows.cast()?;

        let bindings = [
            binding(
                1,
                offset_of!(Row, url),
                offset_of!(Row, url_length),
                offset_of!(Row, url_status),
                size_of::<[u16; 1024]>(),
            ),
            binding(
                2,
                offset_of!(Row, name),
                offset_of!(Row, name_length),
                offset_of!(Row, name_status),
                size_of::<[u16; 512]>(),
            ),
            binding(
                3,
                offset_of!(Row, shown),
                offset_of!(Row, shown_length),
                offset_of!(Row, shown_status),
                size_of::<[u16; 1024]>(),
            ),
        ];
        let accessors: IAccessor = rows.cast()?;
        let mut accessor = HACCESSOR::default();
        accessors.CreateAccessor(
            DBACCESSOR_ROWDATA,
            bindings.len(),
            bindings.as_ptr(),
            0,
            &mut accessor,
            None,
        )?;

        let mut hits = Vec::new();
        let mut row = Box::new(Row {
            url_status: 0,
            name_status: 0,
            shown_status: 0,
            url_length: 0,
            name_length: 0,
            shown_length: 0,
            url: [0; 1024],
            name: [0; 512],
            shown: [0; 1024],
        });
        while hits.len() < limit {
            // One row at a time: the provider fills the array it is pointed at.
            let mut handle = 0usize;
            let mut handles = [&raw mut handle];
            let mut obtained = 0usize;
            rows.GetNextRows(0, 0, &mut obtained, &mut handles)?;
            if obtained == 0 {
                break;
            }
            let read = rows.GetData(handle, accessor, (&raw mut *row).cast());
            let _ = rows.ReleaseRows(
                1,
                &handle,
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            read?;
            let path =
                text(&row.url, row.url_status, row.url_length).and_then(|url| disk_path(&url));
            let name = text(&row.name, row.name_status, row.name_length);
            if let (Some(path), Some(name)) = (path, name) {
                let shown = text(&row.shown, row.shown_status, row.shown_length)
                    .unwrap_or_else(|| path.display().to_string());
                hits.push(Hit { path, name, shown });
            }
        }
        let _ = accessors.ReleaseAccessor(accessor, None);
        Ok(hits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Only reads the index.
    #[test]
    fn the_index_answers() {
        // SAFETY: COM stays initialised for the life of the test thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let hits = find("windows", 3).expect("a query");
        assert!(hits.len() <= 3);
        assert!(
            hits.iter()
                .all(|hit| hit.path.is_absolute() && !hit.name.is_empty())
        );
    }

    #[test]
    fn an_address_of_the_index_becomes_a_path_on_disk() {
        assert_eq!(
            disk_path("file:C:/Users/x/Мої файли/a.txt"),
            Some(PathBuf::from(r"C:\Users\x\Мої файли\a.txt"))
        );
        assert_eq!(disk_path("mapi://inbox/1"), None);
        assert_eq!(disk_path("file://server/share"), None);
    }

    // Only reads the index.
    #[test]
    fn found_files_are_really_there() {
        // SAFETY: COM stays initialised for the life of the test thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let hits = find("png", 3).expect("a query");
        assert!(hits.iter().all(|hit| hit.path.exists()), "{hits:?}");
    }

    #[test]
    fn a_single_letter_is_not_searched() {
        assert!(find("a", 3).expect("skipped").is_empty());
    }
}
