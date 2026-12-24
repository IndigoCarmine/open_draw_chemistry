//! The OLE clipboard on Windows: an `IDataObject` laid out like the one ChemDraw publishes, put
//! on the clipboard with `OleSetClipboard` and flushed at once so it outlives the app.
//!
//! What Word and PowerPoint need to embed on a plain paste (found by pasting ChemDraw's own copy
//! and variations of ours through their COM automation):
//!
//! * "Embed Source" — a compound document whose root class is ChemDraw's CLSID, with
//!   `\1CompObj` and the CDX in `CONTENTS`, as ChemDraw writes it — plus "Object Descriptor".
//!   ChemDraw offers the storage as `TYMED_ISTORAGE`, and so does this object. Ours also holds
//!   the picture (see [`cache_picture`]).
//! * A picture for the object's cached presentation: `CF_ENHMETAFILE` and `CF_METAFILEPICT`.
//! * Nothing Office would rather paste: with a "PNG" on the clipboard Word pastes that picture,
//!   and with any text format PowerPoint pastes a text box. ChemDraw offers neither.
//!
//! `OleFlushClipboard` then renders every format onto the Win32 clipboard (the storage as a
//! compound file in an HGLOBAL, the original media recorded in "Ole Private Data", "OwnerLink" and
//! "Native" added by OLE), which is what ChemDraw leaves behind too; the widget's paste reads
//! its formats from there as before.
//!
//! The 3D view is copied the same way ([`set_3d`]), as an object of this app's 3D class
//! (`crate::ole_server::CLSID_3D`): its "Embed Source" holds the model as MOL2 and the look
//! (see `crate::ole_server::model3d`), its MOL2 is offered on its own as "chemical/x-mol2",
//! and its pictures are the view with a transparent background as an EMF (an alpha-blended
//! bitmap, which Office keeps), and laid over white as a Windows metafile and a DIB for the
//! programs that read only those. Again no "PNG", which Word would paste instead.

use std::mem::ManuallyDrop;

use crate::ole_server::com;
use crate::ole_server::model3d::{self, Object3d};
use crate::ole_server::picture::{self, Emf};
use chembuider_rs::Molecule;
use chembuider_rs::config::StyleConfig;
use chembuider_rs::molecule::{image, ole};
use windows::Win32::Foundation::{
    CLIPBRD_E_CANT_OPEN, DATA_S_SAMEFORMATETC, DV_E_FORMATETC, DV_E_TYMED, E_INVALIDARG, E_NOTIMPL,
    E_POINTER, GlobalFree, HGLOBAL, OLE_E_ADVISENOTSUPPORTED, S_OK,
};
use windows::Win32::Graphics::Gdi::{
    CopyEnhMetaFileW, ENHMETAHEADER, GetDC, GetEnhMetaFileBits, GetEnhMetaFileHeader,
    GetWinMetaFileBits, HENHMETAFILE, MM_ANISOTROPIC, ReleaseDC, SetEnhMetaFileBits,
    SetMetaFileBitsEx,
};
use windows::Win32::System::Com::StructuredStorage::{
    CreateILockBytesOnHGlobal, IPersistStorage, IStorage, StgOpenStorageOnILockBytes,
};
use windows::Win32::System::Com::{
    ADVF_PRIMEFIRST, DATADIR_GET, DVASPECT_CONTENT, FORMATETC, IAdviseSink, IDataObject,
    IDataObject_Impl, IEnumFORMATETC, IEnumSTATDATA, STGM_READWRITE, STGM_SHARE_EXCLUSIVE,
    STGMEDIUM, STGMEDIUM_0, TYMED_ENHMF, TYMED_HGLOBAL, TYMED_ISTORAGE, TYMED_MFPICT,
};
use windows::Win32::System::DataExchange::{METAFILEPICT, RegisterClipboardFormatW};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{IOleCache, OleFlushClipboard, OleInitialize, OleSetClipboard};
use windows::Win32::UI::Shell::SHCreateStdEnumFmtEtc;
use windows::Win32::UI::WindowsAndMessaging::{MSG, PM_NOREMOVE, PM_QS_SENDMESSAGE, PeekMessageW};
use windows::core::{BOOL, Error, GUID, HRESULT, HSTRING, Interface, Ref, Result, implement};

const CF_DIB: u16 = 8;
const CF_ENHMETAFILE: u16 = 14;
const CF_METAFILEPICT: u16 = 3;

/// ChemDraw's class id, {41BA6D21-A02E-11CE-8FD9-0020AFD1F20C}.
const CHEMDRAW_CLSID: GUID = GUID::from_u128(0x41ba6d21_a02e_11ce_8fd9_0020afd1f20c);

/// Put a copy of `mol` on the clipboard: an embeddable ChemDraw object for Office, the pictures
/// (in `style`, the canvas's, so they look as the canvas does), the CDX for ChemDraw and
/// `app_text` (the widget's own JSON) for pasting back here.
///
/// `original` is the ChemDraw document `mol` is all of, if it was read from one: what the editor
/// cannot show or edit is copied along.
pub fn set(
    mol: &Molecule,
    original: Option<&[u8]>,
    style: &StyleConfig,
    app_text: &str,
) -> Result<()> {
    ensure_ole()?;
    publish(DataObject::new(mol, original, style, app_text).into())
}

/// Put a copy of the 3D view on the clipboard: an embeddable object of this app's 3D class for
/// Office (edited again here), with its pictures and its MOL2.
pub fn set_3d(object: &Object3d) -> Result<()> {
    ensure_ole()?;
    publish(DataObject::new_3d(object)?.into())
}

/// Put `object` on the clipboard and render every format at once.
fn publish(object: IDataObject) -> Result<()> {
    // Another program may have the clipboard open for a moment, and neither call waits for it.
    // That program is often Windows' clipboard history (or another viewer), opening it as soon
    // as the object is published to read its formats, which this thread renders: so while it
    // waits, this thread answers the messages sent to it, or the reader would hold the clipboard
    // until it gave up.
    retry_while_busy(|| unsafe { OleSetClipboard(&object) })?;
    // Render everything now: the copy then survives this app quitting, and nothing is asked of
    // this object later from inside another program's paste.
    retry_while_busy(|| unsafe { OleFlushClipboard() })
}

/// `call`, tried again while the clipboard cannot be opened (`CLIPBRD_E_CANT_OPEN`), for up to
/// about [`BUSY_FOR`], handling the messages other programs send this thread meanwhile.
fn retry_while_busy(mut call: impl FnMut() -> Result<()>) -> Result<()> {
    let start = std::time::Instant::now();
    loop {
        match call() {
            Err(e) if e.code() == CLIPBRD_E_CANT_OPEN && start.elapsed() < BUSY_FOR => {
                answer_sent_messages(std::time::Duration::from_millis(25));
            }
            result => return result,
        }
    }
}

/// How long a clipboard call is retried while the clipboard is busy.
const BUSY_FOR: std::time::Duration = std::time::Duration::from_secs(3);

/// For `wait`, handle the messages other threads send this one (a clipboard reader asking the
/// OLE clipboard window to render a format), leaving the posted ones (the window's input) in
/// the queue.
fn answer_sent_messages(wait: std::time::Duration) {
    let until = std::time::Instant::now() + wait;
    while std::time::Instant::now() < until {
        let mut msg = MSG::default();
        // SAFETY: a peek into a local; PM_QS_SENDMESSAGE dispatches sent messages only, and
        // PM_NOREMOVE leaves the queue as it is.
        unsafe {
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE | PM_QS_SENDMESSAGE);
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// OLE on this thread, once. winit has usually done it already (for drag and drop), in which
/// case this only adds a reference; it fails if the thread is a multithreaded apartment.
pub(super) fn ensure_ole() -> Result<()> {
    thread_local! {
        static INITIALIZED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    if INITIALIZED.get() {
        return Ok(());
    }
    unsafe { OleInitialize(None) }?;
    INITIALIZED.set(true);
    Ok(())
}

/// One format the data object offers.
struct Entry {
    format: u16,
    data: Data,
}

enum Data {
    /// Bytes handed out in an HGLOBAL.
    Global(Vec<u8>),
    /// A compound document handed out as an `IStorage`, and the class it is of.
    Storage(Vec<u8>, GUID),
    /// [`DataObject::emf`], as itself…
    EnhMetafile,
    /// …and converted to a Windows metafile ([`DataObject::opaque_emf`] when there is one).
    MetafilePict,
}

impl Data {
    fn tymed(&self) -> u32 {
        (match self {
            Data::Global(_) => TYMED_HGLOBAL,
            Data::Storage(..) => TYMED_ISTORAGE,
            Data::EnhMetafile => TYMED_ENHMF,
            Data::MetafilePict => TYMED_MFPICT,
        })
        .0 as u32
    }
}

#[implement(IDataObject)]
struct DataObject {
    entries: Vec<Entry>,
    emf: Option<Emf>,
    /// The picture for the Windows metafile, when it differs from [`DataObject::emf`] (a 3D
    /// view's over white: a Windows metafile has no alpha).
    opaque_emf: Option<Emf>,
}

impl DataObject {
    fn new(mol: &Molecule, original: Option<&[u8]>, style: &StyleConfig, app_text: &str) -> Self {
        let registered =
            |name: &str| unsafe { RegisterClipboardFormatW(&HSTRING::from(name)) } as u16;
        let mut descriptor = ole::object_descriptor(mol);
        // The picture at the object's size (ChemDraw's scale), so Word and PowerPoint, which
        // size the pasted object from different places, both show it as ChemDraw would.
        let emf = image::molecule_to_emf_styled(mol, style).map(|h| {
            let emf = Emf(HENHMETAFILE(h as _));
            match at_drawn_size(emf.0) {
                Some((extent, scaled)) => {
                    set_descriptor_extent(&mut descriptor, extent);
                    Emf(scaled)
                }
                None => emf,
            }
        });
        let mut entries = Vec::new();
        let mut push = |format: u16, data: Data| entries.push(Entry { format, data });

        // ChemDraw's own order: CDX, then the object (Embed Source + Object Descriptor), then
        // its pictures. Both hold the CDX a file is saved as, which carries the molecule itself
        // (`crate::io`), so an object pasted into Word or PowerPoint and opened here again later
        // loses nothing.
        let cdx = (!mol.is_blank())
            .then(|| crate::io::encode(crate::io::Format::Cdx, mol, original).ok())
            .flatten();
        if let Some(cdx) = &cdx {
            push(
                registered("ChemDraw Interchange Format"),
                Data::Global(cdx.clone()),
            );
        }
        let embed = cdx.as_deref().and_then(|cdx| {
            let object = |picture: Option<&Emf>| {
                com::storage_bytes(|stg| {
                    com::write_object(stg, &CHEMDRAW_CLSID, cdx)?;
                    picture.map_or(Ok(()), |emf| cache_picture(stg, &CHEMDRAW_CLSID, emf))
                })
            };
            object(emf.as_ref()).or_else(|_| object(None)).ok()
        });
        if let Some(embed) = embed {
            push(
                registered("Embed Source"),
                Data::Storage(embed, CHEMDRAW_CLSID),
            );
            push(registered("Object Descriptor"), Data::Global(descriptor));
        }
        if emf.is_some() {
            push(CF_ENHMETAFILE, Data::EnhMetafile);
            push(CF_METAFILEPICT, Data::MetafilePict);
        }
        // A bitmap for programs without metafile support. Deliberately no "PNG": Word pastes a
        // PNG picture in preference to the object. And no text format either: PowerPoint
        // pastes any text as a text box.
        if let Some(dib) = image::molecule_to_dib_styled(mol, style) {
            push(CF_DIB, Data::Global(dib));
        }
        // The widget's paste reads this back first (full fidelity).
        push(
            registered("ChemBuilder Molecule"),
            Data::Global(app_text.as_bytes().to_vec()),
        );
        Self {
            entries,
            emf,
            opaque_emf: None,
        }
    }

    /// The data object of a copy of the 3D view: `object` (a model with its look and picture)
    /// to embed, its pictures and its MOL2.
    fn new_3d(object: &Object3d) -> Result<Self> {
        let registered =
            |name: &str| unsafe { RegisterClipboardFormatW(&HSTRING::from(name)) } as u16;
        let pixels = object.pixels().ok_or(Error::from(E_INVALIDARG))?;
        let extent = object.look.extent;
        let embed = crate::ole_server::com::storage_bytes(|stg| {
            crate::ole_server::com::write_object_3d(stg, Some(object))
        })?;
        let class = GUID::from_u128(crate::ole_server::CLSID_3D);
        let entries = vec![
            Entry {
                format: registered(model3d::MOL2_FORMAT_NAME),
                data: Data::Global(object.mol2.as_bytes().to_vec()),
            },
            Entry {
                format: registered("Embed Source"),
                data: Data::Storage(embed, class),
            },
            Entry {
                format: registered("Object Descriptor"),
                data: Data::Global(model3d::object_descriptor(extent)),
            },
            Entry {
                format: CF_ENHMETAFILE,
                data: Data::EnhMetafile,
            },
            Entry {
                format: CF_METAFILEPICT,
                data: Data::MetafilePict,
            },
            Entry {
                format: CF_DIB,
                data: Data::Global(picture::dib(&pixels)),
            },
        ];
        Ok(Self {
            entries,
            emf: Some(picture::alpha_emf(&pixels, extent)?),
            opaque_emf: Some(picture::opaque_emf(&pixels, extent)?),
        })
    }

    fn formats(&self) -> Vec<FORMATETC> {
        self.entries
            .iter()
            .map(|e| FORMATETC {
                cfFormat: e.format,
                ptd: std::ptr::null_mut(),
                dwAspect: DVASPECT_CONTENT.0,
                lindex: -1,
                tymed: e.data.tymed(),
            })
            .collect()
    }

    /// The entry `format` asks for, or the error QueryGetData/GetData report.
    fn find(&self, format: *const FORMATETC) -> Result<&Entry> {
        let format = unsafe { format.as_ref() }.ok_or(Error::from(E_POINTER))?;
        if format.dwAspect != DVASPECT_CONTENT.0 {
            return Err(DV_E_FORMATETC.into());
        }
        let entry = self
            .entries
            .iter()
            .find(|e| e.format == format.cfFormat)
            .ok_or(Error::from(DV_E_FORMATETC))?;
        if format.tymed & entry.data.tymed() == 0 {
            return Err(DV_E_TYMED.into());
        }
        Ok(entry)
    }

    fn emf(&self) -> Result<HENHMETAFILE> {
        self.emf.as_ref().map(|e| e.0).ok_or(DV_E_FORMATETC.into())
    }

    fn metafile_emf(&self) -> Result<HENHMETAFILE> {
        match &self.opaque_emf {
            Some(emf) => Ok(emf.0),
            None => self.emf(),
        }
    }
}

impl IDataObject_Impl for DataObject_Impl {
    fn GetData(&self, format: *const FORMATETC) -> Result<STGMEDIUM> {
        let entry = self.find(format)?;
        let u = match &entry.data {
            Data::Global(bytes) => STGMEDIUM_0 {
                hGlobal: global(bytes)?,
            },
            Data::Storage(bytes, _) => STGMEDIUM_0 {
                pstg: ManuallyDrop::new(Some(open_storage(bytes)?)),
            },
            Data::EnhMetafile => {
                let copy = unsafe { CopyEnhMetaFileW(self.emf()?, None) };
                if copy.is_invalid() {
                    return Err(Error::from_thread());
                }
                STGMEDIUM_0 { hEnhMetaFile: copy }
            }
            Data::MetafilePict => STGMEDIUM_0 {
                hMetaFilePict: metafile_pict(self.metafile_emf()?)?.0,
            },
        };
        Ok(STGMEDIUM {
            tymed: entry.data.tymed(),
            u,
            pUnkForRelease: ManuallyDrop::new(None),
        })
    }

    /// Office (and OleFlushClipboard) take "Embed Source" this way: into a storage of theirs.
    fn GetDataHere(&self, format: *const FORMATETC, medium: *mut STGMEDIUM) -> Result<()> {
        let entry = self.find(format)?;
        let medium = unsafe { medium.as_ref() }.ok_or(Error::from(E_POINTER))?;
        let Data::Storage(bytes, class) = &entry.data else {
            return Err(DV_E_FORMATETC.into());
        };
        if medium.tymed != TYMED_ISTORAGE.0 as u32 {
            return Err(DV_E_TYMED.into());
        }
        let dest = unsafe { medium.u.pstg.as_ref() }.ok_or(Error::from(E_INVALIDARG))?;
        let source = open_storage(bytes)?;
        unsafe {
            source.CopyTo(None, None, dest)?;
            dest.SetClass(class)
        }
    }

    fn QueryGetData(&self, format: *const FORMATETC) -> HRESULT {
        match self.find(format) {
            Ok(_) => S_OK,
            Err(e) => e.code(),
        }
    }

    fn GetCanonicalFormatEtc(&self, _in: *const FORMATETC, out: *mut FORMATETC) -> HRESULT {
        if let Some(out) = unsafe { out.as_mut() } {
            out.ptd = std::ptr::null_mut();
        }
        DATA_S_SAMEFORMATETC
    }

    fn SetData(&self, _: *const FORMATETC, _: *const STGMEDIUM, _: BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn EnumFormatEtc(&self, direction: u32) -> Result<IEnumFORMATETC> {
        if direction != DATADIR_GET.0 as u32 {
            return Err(E_NOTIMPL.into());
        }
        unsafe { SHCreateStdEnumFmtEtc(&self.formats()) }
    }

    fn DAdvise(&self, _: *const FORMATETC, _: u32, _: Ref<IAdviseSink>) -> Result<u32> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn DUnadvise(&self, _: u32) -> Result<()> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn EnumDAdvise(&self) -> Result<IEnumSTATDATA> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
}

/// A movable HGLOBAL holding `bytes`, owned by whoever receives it.
pub(super) fn global(bytes: &[u8]) -> Result<HGLOBAL> {
    unsafe {
        let handle = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1))?;
        let ptr = GlobalLock(handle) as *mut u8;
        if ptr.is_null() {
            let _ = GlobalFree(Some(handle));
            return Err(Error::from_thread());
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
        let _ = GlobalUnlock(handle);
        Ok(handle)
    }
}

/// A compound document's bytes opened as an `IStorage` (over its own copy in memory).
fn open_storage(bytes: &[u8]) -> Result<IStorage> {
    let handle = global(bytes)?;
    let lock_bytes = match unsafe { CreateILockBytesOnHGlobal(Some(handle), true) } {
        Ok(lock_bytes) => lock_bytes,
        Err(e) => {
            unsafe {
                let _ = GlobalFree(Some(handle));
            }
            return Err(e);
        }
    };
    unsafe {
        StgOpenStorageOnILockBytes(
            &lock_bytes,
            None,
            STGM_READWRITE | STGM_SHARE_EXCLUSIVE,
            None,
            None,
        )
    }
}

/// The size (HIMETRIC) of what `emf`, a picture of a drawing, draws at the drawing's own scale.
/// The object is made just this large: a size of any other proportions stretches the picture.
fn drawn_extent(emf: HENHMETAFILE) -> Option<(i32, i32)> {
    let mut header = ENHMETAHEADER::default();
    // SAFETY: `header` is as large as said.
    if unsafe { GetEnhMetaFileHeader(emf, size_of::<ENHMETAHEADER>() as u32, Some(&mut header)) }
        == 0
    {
        return None;
    }
    // One of its device's units is one pixel of the picture.
    let b = header.rclBounds;
    let himetric = |px: i32| (px as f32 * image::PT_PER_PX * 2540.0 / 72.0).round() as i32;
    Some((himetric(b.right - b.left), himetric(b.bottom - b.top)))
        .filter(|&(cx, cy)| cx > 0 && cy > 0)
}

/// The space ChemDraw leaves round a drawing on each side when it says how large the object is
/// (measured, 2 pt). Where it is installed Word takes the size from it, so our picture has the
/// same space: without, it would be stretched to fill it.
const OBJECT_MARGIN: i32 = 71;

/// A copy of `emf`, a picture of a drawing, framed as large as the drawing is with
/// [`OBJECT_MARGIN`] round it, and that size.
/// (The frame GDI gives it goes by the size the monitor claims to have, which is often not
/// true, nor in proportion.)
pub(crate) fn at_drawn_size(emf: HENHMETAFILE) -> Option<((i32, i32), HENHMETAFILE)> {
    let (cx, cy) = drawn_extent(emf)?;
    let framed = with_frame(emf, cx, cy)?;
    Some(((cx + 2 * OBJECT_MARGIN, cy + 2 * OBJECT_MARGIN), framed))
}

/// Set the object's size in an OBJECTDESCRIPTOR (`sizel`, HIMETRIC).
fn set_descriptor_extent(descriptor: &mut [u8], (cx, cy): (i32, i32)) {
    if let Some(sizel) = descriptor.get_mut(24..32) {
        sizel[..4].copy_from_slice(&cx.to_le_bytes());
        sizel[4..].copy_from_slice(&cy.to_le_bytes());
    }
}

/// A copy of `emf` whose picture is `cx` × `cy` HIMETRIC, and [`OBJECT_MARGIN`] more on each
/// side: the frame and the reference
/// device's physical size are scaled together in the header, so the drawing (kept in device
/// units) still fills the frame. (Replaying it into a new metafile instead gave a picture
/// PowerPoint refused to paste.)
fn with_frame(emf: HENHMETAFILE, cx: i32, cy: i32) -> Option<HENHMETAFILE> {
    // ENHMETAHEADER offsets: rclFrame 24..40, szlMillimeters 80..88, nSize 4..8 and, when the
    // header is that long, szlMicrometers 100..108.
    const FRAME: usize = 24;
    const MILLIMETERS: usize = 80;
    const MICROMETERS: usize = 100;
    let size = unsafe { GetEnhMetaFileBits(emf, None) } as usize;
    let mut bits = vec![0u8; size];
    if size < MILLIMETERS + 8
        || unsafe { GetEnhMetaFileBits(emf, Some(&mut bits)) } as usize != size
    {
        return None;
    }
    let read = |bits: &[u8], at: usize| i32::from_le_bytes(bits[at..at + 4].try_into().unwrap());
    let header_size = read(&bits, 4) as usize;
    let (left, top) = (read(&bits, FRAME), read(&bits, FRAME + 4));
    let (width, height) = (read(&bits, FRAME + 8) - left, read(&bits, FRAME + 12) - top);
    if width <= 0 || height <= 0 {
        return None;
    }
    let scale = |bits: &mut [u8], at: usize, to: i32, from: i32| {
        let value = (i64::from(read(bits, at)) * i64::from(to) / i64::from(from)) as i32;
        bits[at..at + 4].copy_from_slice(&value.to_le_bytes());
    };
    // Every HIMETRIC quantity scales by the same factor, so the frame keeps covering the same
    // device units.
    scale(&mut bits, FRAME, cx, width);
    scale(&mut bits, FRAME + 4, cy, height);
    let (left, top) = (read(&bits, FRAME), read(&bits, FRAME + 4));
    let m = OBJECT_MARGIN;
    for (k, edge) in [left - m, top - m, left + cx + m, top + cy + m]
        .into_iter()
        .enumerate()
    {
        bits[FRAME + 4 * k..FRAME + 4 * k + 4].copy_from_slice(&edge.to_le_bytes());
    }
    scale(&mut bits, MILLIMETERS, cx, width);
    scale(&mut bits, MILLIMETERS + 4, cy, height);
    if header_size >= MICROMETERS + 8 {
        scale(&mut bits, MICROMETERS, cx, width);
        scale(&mut bits, MICROMETERS + 4, cy, height);
    }
    let scaled = unsafe { SetEnhMetaFileBits(&bits) };
    (!scaled.is_invalid()).then_some(scaled)
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CreateDataCache(
        outer: *mut core::ffi::c_void,
        class: *const GUID,
        iid: *const GUID,
        out: *mut *mut core::ffi::c_void,
    ) -> HRESULT;
}

/// Keep `emf` in the object's storage as its cached presentation (`\2OlePres000`).
///
/// Where ChemDraw is installed, Office starts it on a paste to draw an object that has none, and
/// shows ChemDraw's picture of the CDX rather than ours. With one it shows this.
fn cache_picture(stg: &IStorage, class: &GUID, emf: &Emf) -> Result<()> {
    let format = FORMATETC {
        cfFormat: CF_ENHMETAFILE,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_ENHMF.0 as u32,
    };
    let medium = STGMEDIUM {
        tymed: TYMED_ENHMF.0 as u32,
        u: STGMEDIUM_0 {
            hEnhMetaFile: emf.0,
        },
        pUnkForRelease: ManuallyDrop::new(None),
    };
    // SAFETY: the cache is created with the interface asked for and owned by `cache`; it copies
    // the metafile (`frelease` false), which `emf` still owns, and lets go of `stg` at the end.
    unsafe {
        let mut raw = std::ptr::null_mut();
        CreateDataCache(std::ptr::null_mut(), class, &IOleCache::IID, &mut raw).ok()?;
        let cache = IOleCache::from_raw(raw);
        let persist: IPersistStorage = cache.cast()?;
        persist.InitNew(stg)?;
        cache.Cache(&format, ADVF_PRIMEFIRST.0 as u32)?;
        cache.SetData(&format, &medium, false)?;
        persist.Save(stg, true)?;
        persist.HandsOffStorage()?;
    }
    Ok(())
}

/// `emf` as a CF_METAFILEPICT: a Windows metafile in an HGLOBAL'd METAFILEPICT, sized in
/// HIMETRIC from the EMF's frame.
fn metafile_pict(emf: HENHMETAFILE) -> Result<HGLOBAL> {
    unsafe {
        let mut header = ENHMETAHEADER::default();
        if GetEnhMetaFileHeader(emf, size_of::<ENHMETAHEADER>() as u32, Some(&mut header)) == 0 {
            return Err(Error::from_thread());
        }
        let dc = GetDC(None);
        let size = GetWinMetaFileBits(emf, None, MM_ANISOTROPIC.0, dc);
        let mut bits = vec![0u8; size as usize];
        let written = GetWinMetaFileBits(emf, Some(&mut bits), MM_ANISOTROPIC.0, dc);
        ReleaseDC(None, dc);
        if size == 0 || written != size {
            return Err(Error::from_thread());
        }
        let metafile = SetMetaFileBitsEx(&bits);
        if metafile.is_invalid() {
            return Err(Error::from_thread());
        }
        let frame = header.rclFrame; // already in .01 mm
        let pict = METAFILEPICT {
            mm: MM_ANISOTROPIC.0,
            xExt: frame.right - frame.left,
            yExt: frame.bottom - frame.top,
            hMF: metafile,
        };
        let bytes =
            std::slice::from_raw_parts((&raw const pict).cast::<u8>(), size_of::<METAFILEPICT>());
        global(bytes)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use chembuider_rs::BondOrder;
    use windows::Win32::System::Com::STATSTG;
    use windows::Win32::System::Ole::ReleaseStgMedium;

    /// Benzene, drawn as the editor would (1.5-unit bonds).
    fn benzene() -> Molecule {
        let mut mol = Molecule::default();
        let ids: Vec<u32> = (0..6)
            .map(|i| {
                let a = std::f32::consts::FRAC_PI_3 * i as f32;
                mol.add_atom("C".to_string(), [1.5 * a.cos(), 1.5 * a.sin()], 0)
            })
            .collect();
        for i in 0..6 {
            let order = if i % 2 == 0 {
                BondOrder::Double
            } else {
                BondOrder::Single
            };
            mol.add_bond(ids[i], ids[(i + 1) % 6], order);
        }
        mol
    }

    fn format_of(object: &IDataObject, name: &str) -> FORMATETC {
        let format = unsafe { RegisterClipboardFormatW(&HSTRING::from(name)) } as u16;
        let all: Vec<FORMATETC> = unsafe {
            let e = object.EnumFormatEtc(DATADIR_GET.0 as u32).unwrap();
            let mut out = Vec::new();
            let mut one = [FORMATETC::default()];
            while e.Next(&mut one, None) == S_OK {
                out.push(one[0]);
            }
            out
        };
        *all.iter().find(|f| f.cfFormat == format).unwrap()
    }

    #[test]
    fn offers_embed_source_as_a_chemdraw_storage() {
        unsafe { OleInitialize(None) }.unwrap();
        let object: IDataObject = DataObject::new(
            &benzene(),
            None,
            &StyleConfig::default(),
            "chembuilder-mol:{}",
        )
        .into();
        let format = format_of(&object, "Embed Source");
        assert_eq!(format.tymed, TYMED_ISTORAGE.0 as u32);
        unsafe {
            assert_eq!(object.QueryGetData(&format), S_OK);
            let mut medium = object.GetData(&format).unwrap();
            let storage = medium.u.pstg.as_ref().unwrap();
            let mut stat = STATSTG::default();
            storage.Stat(&mut stat, 1).unwrap(); // STATFLAG_NONAME
            assert_eq!(stat.clsid, CHEMDRAW_CLSID);
            ReleaseStgMedium(&mut medium);
        }
    }

    #[test]
    fn offers_the_formats_paste_back_and_chemdraw_read() {
        unsafe { OleInitialize(None) }.unwrap();
        let object: IDataObject = DataObject::new(
            &benzene(),
            None,
            &StyleConfig::default(),
            "chembuilder-mol:{}",
        )
        .into();
        for name in [
            "ChemBuilder Molecule",
            "ChemDraw Interchange Format",
            "Object Descriptor",
        ] {
            let format = format_of(&object, name);
            assert_eq!(format.tymed, TYMED_HGLOBAL.0 as u32, "{name}");
            unsafe {
                let mut medium = object.GetData(&format).unwrap();
                assert!(!medium.u.hGlobal.is_invalid(), "{name}");
                ReleaseStgMedium(&mut medium);
            }
        }
        // Asking for a medium a format is not offered in is refused.
        let mut wrong = format_of(&object, "ChemBuilder Molecule");
        wrong.tymed = TYMED_ISTORAGE.0 as u32;
        assert_eq!(unsafe { object.QueryGetData(&wrong) }, DV_E_TYMED);
    }

    /// The CDX and the embedded object's `CONTENTS` are the CDX a file is saved as: opened here
    /// again they give back the copied molecule exactly, a group's hydrogen and all.
    #[test]
    fn the_cdx_and_the_embedded_object_give_back_the_molecule() {
        use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
        unsafe { OleInitialize(None) }.unwrap();
        let mut mol = benzene();
        mol.name = "phenol".to_owned();
        let c = mol.atoms[0].id;
        let o = mol.add_atom("O".to_owned(), [3.0, 0.0], 0);
        let h = mol.add_atom("H".to_owned(), [4.0, 0.0], 0);
        mol.add_bond(c, o, BondOrder::Single);
        mol.add_bond(o, h, BondOrder::Single);
        mol.atom_by_id_mut(h).unwrap().group_h = true;
        let object: IDataObject =
            DataObject::new(&mol, None, &StyleConfig::default(), "chembuilder-mol:{}").into();
        let read = |cdx: &[u8]| crate::io::decode(crate::io::Format::Cdx, cdx).unwrap();
        unsafe {
            let mut medium = object
                .GetData(&format_of(&object, "ChemDraw Interchange Format"))
                .unwrap();
            let size = GlobalSize(medium.u.hGlobal);
            let ptr = GlobalLock(medium.u.hGlobal) as *const u8;
            let cdx = std::slice::from_raw_parts(ptr, size).to_vec();
            let _ = GlobalUnlock(medium.u.hGlobal);
            ReleaseStgMedium(&mut medium);
            // The global may be rounded up past the CDX; the reader stops at its end.
            assert_eq!(read(&cdx).molecule, mol);

            let mut medium = object.GetData(&format_of(&object, "Embed Source")).unwrap();
            let storage = medium.u.pstg.as_ref().unwrap();
            let contents = crate::ole::paste::structure_from_storage(storage).unwrap();
            ReleaseStgMedium(&mut medium);
            assert_eq!(read(&contents).molecule, mol);
        }
    }

    #[test]
    fn offers_both_metafile_pictures() {
        unsafe { OleInitialize(None) }.unwrap();
        let object: IDataObject = DataObject::new(
            &benzene(),
            None,
            &StyleConfig::default(),
            "chembuilder-mol:{}",
        )
        .into();
        for (format, tymed) in [
            (CF_ENHMETAFILE, TYMED_ENHMF),
            (CF_METAFILEPICT, TYMED_MFPICT),
        ] {
            let request = FORMATETC {
                cfFormat: format,
                ptd: std::ptr::null_mut(),
                dwAspect: DVASPECT_CONTENT.0,
                lindex: -1,
                tymed: tymed.0 as u32,
            };
            unsafe {
                let mut medium = object.GetData(&request).unwrap();
                assert_eq!(medium.tymed, tymed.0 as u32);
                ReleaseStgMedium(&mut medium);
            }
        }
    }

    /// Soft grey pixels (a blurred shadow's) in `emf` played back on white by GDI, and in the
    /// Windows metafile CF_METAFILEPICT is made of (as [`metafile_pict`] converts it) played
    /// back the same way. Frees `emf`.
    pub(crate) fn shadow_pixels(emf: HENHMETAFILE) -> (usize, usize) {
        use windows::Win32::Graphics::Gdi::{
            BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
            DeleteDC, DeleteEnhMetaFile, DeleteMetaFile, DeleteObject, HDC, PlayEnhMetaFile,
            PlayMetaFile, SelectObject, SetMapMode, SetViewportExtEx,
        };
        const SIDE: i32 = 300;
        let grey = |draw: &dyn Fn(HDC)| unsafe {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: SIDE,
                    biHeight: -SIDE,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let dc = CreateCompatibleDC(None);
            let mut bits = std::ptr::null_mut();
            let bitmap =
                CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
            let len = (SIDE * SIDE * 4) as usize;
            std::ptr::write_bytes(bits.cast::<u8>(), 0xFF, len);
            let old = SelectObject(dc, bitmap.into());
            draw(dc);
            let pixels = std::slice::from_raw_parts(bits.cast::<u8>(), len);
            let level = |p: &[u8]| (u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])) / 3;
            let count = pixels
                .chunks(4)
                .filter(|p| (120..250).contains(&level(p)))
                .count();
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            count
        };
        let rect = windows::Win32::Foundation::RECT {
            left: 0,
            top: 0,
            right: SIDE,
            bottom: SIDE,
        };
        let by_gdi = grey(&|dc| unsafe {
            assert!(PlayEnhMetaFile(dc, emf, &rect).as_bool());
        });
        let pict = metafile_pict(emf).unwrap();
        unsafe {
            let _ = DeleteEnhMetaFile(Some(emf));
            let p = windows::Win32::System::Memory::GlobalLock(pict).cast::<METAFILEPICT>();
            let wmf = (*p).hMF;
            let _ = windows::Win32::System::Memory::GlobalUnlock(pict);
            let as_wmf = grey(&|dc| {
                SetMapMode(dc, MM_ANISOTROPIC);
                let _ = SetViewportExtEx(dc, SIDE, SIDE, None);
                assert!(PlayMetaFile(dc, wmf).as_bool());
            });
            let _ = DeleteMetaFile(wmf);
            let _ = GlobalFree(Some(pict));
            (by_gdi, as_wmf)
        }
    }

    /// Benzene, every atom casting the default (soft grey) shadow.
    pub(crate) fn shadowed_benzene() -> Molecule {
        let mut mol = benzene();
        for atom in &mut mol.atoms {
            atom.shadow = Some(Default::default());
        }
        mol
    }

    /// A shadow survives the copy: in the EMF (played by GDI), in the Windows metafile made
    /// from it (CF_METAFILEPICT, which the conversion used to strip of the shadow's
    /// alpha-blended bitmap), and in the embedded object's CDX, from which the object's server
    /// draws the picture again (on double-click and close).
    #[test]
    fn a_shadow_survives_the_copy() {
        unsafe { OleInitialize(None) }.unwrap();
        let style = StyleConfig::default();
        let plain = DataObject::new(&benzene(), None, &style, "x");
        let (plain_emf, plain_wmf) =
            shadow_pixels(unsafe { CopyEnhMetaFileW(plain.emf().unwrap(), None) });
        let object = DataObject::new(&shadowed_benzene(), None, &style, "x");
        let (emf, wmf) = shadow_pixels(unsafe { CopyEnhMetaFileW(object.emf().unwrap(), None) });
        assert!(
            emf > 2000 && emf > 20 * plain_emf.max(1),
            "{emf} grey pixels, {plain_emf} unshadowed"
        );
        assert!(
            (wmf as f32 / emf as f32 - 1.0).abs() < 0.15 && plain_wmf < emf / 20,
            "{wmf} grey pixels in the Windows metafile, {emf} in the EMF"
        );

        let data: IDataObject = object.into();
        let format = format_of(&data, "Embed Source");
        unsafe {
            let mut medium = data.GetData(&format).unwrap();
            let storage = medium.u.pstg.as_ref().unwrap();
            let cdx =
                crate::ole_server::com::read_stream(storage, &HSTRING::from("CONTENTS")).unwrap();
            let back = chembuider_rs::molecule::cdx::cdx_bytes_to_molecule(&cdx).unwrap();
            assert!(back.atoms.iter().all(|a| a.shadow.is_some()));
            ReleaseStgMedium(&mut medium);
        }
    }

    /// The copy's bitmap is drawn in the copy's style (the canvas's), as its metafile is.
    #[test]
    fn the_dib_is_drawn_in_the_copys_style() {
        unsafe { OleInitialize(None) }.unwrap();
        let wide = StyleConfig {
            bond_width: StyleConfig::default().bond_width * 3.0,
            ..StyleConfig::default()
        };
        let dib = |style: &StyleConfig| {
            let object = DataObject::new(&benzene(), None, style, "x");
            let entry = object.entries.into_iter().find(|e| e.format == CF_DIB);
            match entry.map(|e| e.data) {
                Some(Data::Global(bytes)) => bytes,
                _ => panic!("no DIB"),
            }
        };
        let ink = |bytes: Vec<u8>| bytes[40..].iter().filter(|&&v| v < 96).count();
        let (plain, styled) = (ink(dib(&StyleConfig::default())), ink(dib(&wide)));
        assert!(
            styled as f32 > 1.5 * plain as f32,
            "{styled} dark bytes, {plain} by default"
        );
    }

    fn object_3d() -> Object3d {
        let model = crate::ole_server::model3d::tests::ethanol();
        let mut object = Object3d::new(&model, model3d::Look3d::default(), None).unwrap();
        // A 6 × 4 picture: a half-transparent dot on a clear background.
        let mut rgba = vec![0u8; 6 * 4 * 4];
        rgba[(6 + 2) * 4..(6 + 2) * 4 + 4].copy_from_slice(&[100, 50, 25, 128]);
        object.set_picture(&crate::ui::viewport3d::Picture {
            rgba,
            width: 6,
            height: 4,
            px_per_point: 2.0,
        });
        object
    }

    #[test]
    fn a_3d_copy_offers_its_object_mol2_and_pictures() {
        unsafe { OleInitialize(None) }.unwrap();
        let source = object_3d();
        let object: IDataObject = DataObject::new_3d(&source).unwrap().into();
        // The object Office embeds: a storage of the 3D class holding the model and look.
        let format = format_of(&object, "Embed Source");
        assert_eq!(format.tymed, TYMED_ISTORAGE.0 as u32);
        unsafe {
            let mut medium = object.GetData(&format).unwrap();
            let storage = medium.u.pstg.as_ref().unwrap().clone();
            let mut stat = STATSTG::default();
            storage.Stat(&mut stat, 1).unwrap();
            assert_eq!(stat.clsid, GUID::from_u128(crate::ole_server::CLSID_3D));
            let back = crate::ole_server::com::read_object_3d(&storage).unwrap();
            assert_eq!(back, source);
            drop(storage);
            ReleaseStgMedium(&mut medium);
        }
        // The MOL2 and the descriptor, in global memory.
        for name in [model3d::MOL2_FORMAT_NAME, "Object Descriptor"] {
            let format = format_of(&object, name);
            assert_eq!(format.tymed, TYMED_HGLOBAL.0 as u32, "{name}");
        }
        // No PNG (Word would paste the picture) and no text (PowerPoint would paste a text box).
        let all: Vec<u16> = unsafe {
            let e = object.EnumFormatEtc(DATADIR_GET.0 as u32).unwrap();
            let mut out = Vec::new();
            let mut one = [FORMATETC::default()];
            while e.Next(&mut one, None) == S_OK {
                out.push(one[0].cfFormat);
            }
            out
        };
        let png = unsafe { RegisterClipboardFormatW(&HSTRING::from("PNG")) } as u16;
        assert!(!all.contains(&png));
        assert!(
            !all.contains(&1) && !all.contains(&13),
            "CF_TEXT / CF_UNICODETEXT"
        );
        assert!(all.contains(&CF_DIB));
    }

    #[test]
    fn a_3d_copys_emf_keeps_the_alpha_and_its_windows_metafile_is_opaque() {
        use windows::Win32::Graphics::Gdi::{EMR_ALPHABLEND, EMR_STRETCHDIBITS};
        unsafe { OleInitialize(None) }.unwrap();
        let object: IDataObject = DataObject::new_3d(&object_3d()).unwrap().into();
        let records = |emf: HENHMETAFILE| -> Vec<u32> {
            let size = unsafe { GetEnhMetaFileBits(emf, None) } as usize;
            let mut bits = vec![0u8; size];
            unsafe { GetEnhMetaFileBits(emf, Some(&mut bits)) };
            let mut out = Vec::new();
            let mut at = 0;
            while at + 8 <= bits.len() {
                out.push(u32::from_le_bytes(bits[at..at + 4].try_into().unwrap()));
                let len = u32::from_le_bytes(bits[at + 4..at + 8].try_into().unwrap()) as usize;
                if len == 0 {
                    break;
                }
                at += len;
            }
            out
        };
        let request = |format: u16, tymed: i32| FORMATETC {
            cfFormat: format,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: tymed as u32,
        };
        unsafe {
            let mut medium = object
                .GetData(&request(CF_ENHMETAFILE, TYMED_ENHMF.0))
                .unwrap();
            let kinds = records(medium.u.hEnhMetaFile);
            assert!(kinds.contains(&(EMR_ALPHABLEND.0)), "{kinds:?}");
            ReleaseStgMedium(&mut medium);
            let mut medium = object
                .GetData(&request(CF_METAFILEPICT, TYMED_MFPICT.0))
                .unwrap();
            assert_eq!(medium.tymed, TYMED_MFPICT.0 as u32);
            ReleaseStgMedium(&mut medium);
            // The opaque picture the Windows metafile is made from has no alpha blend.
            let opaque = DataObject::new_3d(&object_3d()).unwrap();
            let kinds = records(opaque.metafile_emf().unwrap());
            assert!(kinds.contains(&(EMR_STRETCHDIBITS.0)), "{kinds:?}");
            assert!(!kinds.contains(&(EMR_ALPHABLEND.0)));
        }
        // The DIB is opaque: what has no alpha is laid over white.
        let dib_format = request(CF_DIB, TYMED_HGLOBAL.0);
        unsafe {
            let mut medium = object.GetData(&dib_format).unwrap();
            let g = medium.u.hGlobal;
            let p = windows::Win32::System::Memory::GlobalLock(g).cast::<u8>();
            let dib = std::slice::from_raw_parts(p, 40 + 6 * 4 * 4);
            assert!(dib[40..].chunks(4).all(|px| px[3] == 255));
            assert_eq!(
                &dib[40..44],
                &[255, 255, 255, 255],
                "the clear corner is white"
            );
            let _ = windows::Win32::System::Memory::GlobalUnlock(g);
            ReleaseStgMedium(&mut medium);
        }
    }

    /// A copy of the 3D view with the outline on, drawn on the GPU as Copy draws it: Word gets
    /// the rim in every picture it may show — the alpha-blended EMF, the opaque one its
    /// Windows metafile is made from, the DIB — and the embedded object keeps the outline in
    /// its look, so it is drawn again with it after an edit.
    #[test]
    #[ignore = "draws on a GPU: run with --ignored"]
    fn a_3d_copys_pictures_keep_the_outline() {
        use crate::ui::viewport3d::tests::{headless_render_state, rim_pixels};
        use crate::ui::viewport3d::{Style3d, Viewport3d};
        use windows::Win32::Foundation::RECT;
        use windows::Win32::Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection,
            DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, PlayEnhMetaFile, SelectObject,
        };
        let Some(render_state) = headless_render_state() else {
            eprintln!("no GPU: skipped");
            return;
        };
        unsafe { OleInitialize(None) }.unwrap();
        let model = crate::ole_server::model3d::tests::ethanol();
        let look = model3d::Look3d {
            style: Style3d::BallAndStick,
            outline: true,
            ..model3d::Look3d::default()
        };
        let picture = Viewport3d::render_picture(&render_state, &model, &look).unwrap();
        let source = Object3d::new(&model, look, Some(&picture)).unwrap();
        let pixels = source.pixels().unwrap();
        let rim = rim_pixels(&pixels.rgba);
        assert!(rim > 500, "{rim}");
        // Dark in blue, green and red, whatever GDI leaves in the alpha byte.
        let dark = |bgra: &[u8]| {
            bgra.as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0].max(p[1]).max(p[2]) < 20)
                .count()
        };
        let (w, h) = (pixels.width as i32, pixels.height as i32);
        // `emf` played onto white at the picture's size, as BGRA from the top row.
        let play = |emf: HENHMETAFILE| unsafe {
            let dc = CreateCompatibleDC(None);
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap =
                CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
            let old = SelectObject(dc, bitmap.into());
            let len = (w * h * 4) as usize;
            std::ptr::write_bytes(bits.cast::<u8>(), 255, len);
            let frame = RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            };
            assert!(PlayEnhMetaFile(dc, emf, &frame).as_bool());
            let _ = GdiFlush();
            let out = std::slice::from_raw_parts(bits.cast::<u8>(), len).to_vec();
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            out
        };
        let data = DataObject::new_3d(&source).unwrap();
        for (name, emf) in [
            ("alpha EMF", data.emf().unwrap()),
            ("opaque EMF", data.metafile_emf().unwrap()),
        ] {
            // Played back the bitmap is stretched to the frame and back (a pixel more or less,
            // smoothed in the opaque one), which thins the rim a little.
            let shown = dark(&play(emf));
            assert!(shown * 4 >= rim * 3, "{name}: {shown} of {rim}");
        }

        let object: IDataObject = data.into();
        let request = |format: u16, tymed: i32| FORMATETC {
            cfFormat: format,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: tymed as u32,
        };
        unsafe {
            let mut medium = object.GetData(&request(CF_DIB, TYMED_HGLOBAL.0)).unwrap();
            let g = medium.u.hGlobal;
            let p = GlobalLock(g).cast::<u8>();
            let dib = std::slice::from_raw_parts(p, 40 + (w * h * 4) as usize);
            let shown = rim_pixels(&dib[40..]);
            assert!(shown * 10 >= rim * 9, "DIB: {shown} of {rim}");
            let _ = GlobalUnlock(g);
            ReleaseStgMedium(&mut medium);

            let format = format_of(&object, "Embed Source");
            let mut medium = object.GetData(&format).unwrap();
            let storage = medium.u.pstg.as_ref().unwrap().clone();
            let back = crate::ole_server::com::read_object_3d(&storage).unwrap();
            assert!(back.look.outline, "the embedded object keeps the outline");
            drop(storage);
            ReleaseStgMedium(&mut medium);
        }
    }

    #[test]
    fn a_3d_copy_needs_a_picture() {
        unsafe { OleInitialize(None) }.unwrap();
        let mut object = object_3d();
        object.png.clear();
        assert!(DataObject::new_3d(&object).is_err());
    }

    /// Puts a copy of ethanol's 3D model on the real clipboard, as Copy in the 3D view does,
    /// with a picture drawn by hand (the tests have no GPU): paste it into Word or PowerPoint.
    ///   cargo test --lib ole::clipboard::tests::put_3d_model_on_clipboard -- --ignored
    #[test]
    #[ignore = "overwrites the system clipboard"]
    fn put_3d_model_on_clipboard() {
        let model = crate::ole_server::model3d::tests::ethanol();
        let mut object = Object3d::new(&model, model3d::Look3d::default(), None).unwrap();
        // A shaded disc on a clear background, 240 × 160.
        let (w, h) = (240u32, 160u32);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let (dx, dy) = (x as f32 - 120.0, y as f32 - 80.0);
                let d = (dx * dx + dy * dy).sqrt();
                if d < 70.0 {
                    let i = ((y * w + x) * 4) as usize;
                    let shade = (255.0 * (1.0 - d / 90.0)) as u8;
                    rgba[i..i + 4].copy_from_slice(&[shade, shade / 3, 40, 255]);
                }
            }
        }
        object.set_picture(&crate::ui::viewport3d::Picture {
            rgba,
            width: w,
            height: h,
            px_per_point: 2.0,
        });
        set_3d(&object).unwrap();
    }

    /// The object is as large as its picture, and the picture in the proportions it is drawn
    /// in: stretched, it would not be what the canvas shows. It is kept in the object's storage
    /// too, and the object holds the selection alone.
    #[test]
    fn the_copied_object_is_the_picture_drawn_at_its_own_size() {
        let mut editor = chembuider_rs::ChemStructEditor::default();
        let mol = &mut editor.molecule;
        let a = mol.add_atom("C".into(), [0.0, 0.0], 0);
        let b = mol.add_atom("O".into(), [30.0, 3.0], 0);
        mol.add_bond(a, b, BondOrder::Single);
        mol.add_atom("N".into(), [0.0, 40.0], 0);
        editor.selected_atoms = [a, b].into();
        let part = editor.copied_part().unwrap();
        assert_eq!(part.atoms.len(), 2);
        let object = DataObject::new(&part, None, &StyleConfig::default(), "");
        let mut header = ENHMETAHEADER::default();
        let size = size_of::<ENHMETAHEADER>() as u32;
        assert!(
            unsafe { GetEnhMetaFileHeader(object.emf().unwrap(), size, Some(&mut header)) } > 0
        );
        let (drawn, frame) = (header.rclBounds, header.rclFrame);
        let per_px = [
            (frame.right - frame.left - 2 * OBJECT_MARGIN) as f32
                / (drawn.right - drawn.left) as f32,
            (frame.bottom - frame.top - 2 * OBJECT_MARGIN) as f32
                / (drawn.bottom - drawn.top) as f32,
        ];
        let true_size = image::PT_PER_PX * 2540.0 / 72.0;
        for v in per_px {
            assert!((v / true_size - 1.0).abs() < 0.01, "{per_px:?} {true_size}");
        }
        let descriptor = object
            .entries
            .iter()
            .find_map(|e| match &e.data {
                Data::Global(d) if d.get(4..20) == Some(&ole::CHEMDRAW_CLSID[..]) => Some(d),
                _ => None,
            })
            .expect("an object descriptor");
        let field = |at: usize| i32::from_le_bytes(descriptor[at..at + 4].try_into().unwrap());
        assert_eq!(field(24), frame.right - frame.left);
        assert_eq!(field(28), frame.bottom - frame.top);
        let storage = object
            .entries
            .iter()
            .find_map(|e| match &e.data {
                Data::Storage(bytes, _) => Some(bytes),
                _ => None,
            })
            .expect("an embedded object");
        let name: Vec<u8> = "\u{2}OlePres000"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert!(storage.windows(name.len()).any(|w| w == name));
    }

    /// Puts the CDX file named by `ODC_COPY` on the clipboard as Edit > Copy does with the file
    /// open; with `ODC_SELECT` (`x0 y0 x1 y1`, molecule units) only the atoms in that box.
    ///   cargo test --lib ole::clipboard::tests::put_file_on_clipboard -- --ignored
    #[test]
    #[ignore = "overwrites the system clipboard"]
    fn put_file_on_clipboard() {
        let bytes = std::fs::read(std::env::var("ODC_COPY").unwrap()).unwrap();
        let loaded = crate::io::decode(crate::io::Format::Cdx, &bytes).unwrap();
        let mut editor = chembuider_rs::ChemStructEditor::default();
        editor.molecule = loaded.molecule;
        if let Ok(area) = std::env::var("ODC_SELECT") {
            let v: Vec<f32> = area
                .split_whitespace()
                .map(|v| v.parse().unwrap())
                .collect();
            let inside = |p: [f32; 2]| p[0] >= v[0] && p[1] >= v[1] && p[0] <= v[2] && p[1] <= v[3];
            editor.selected_atoms = editor
                .molecule
                .atoms
                .iter()
                .filter(|a| inside(a.pos))
                .map(|a| a.id)
                .collect();
            assert!(!editor.selected_atoms.is_empty());
        }
        assert!(crate::ole::copy(
            &editor,
            Some(&loaded.original),
            &egui::Context::default()
        ));
    }

    /// Puts a copy of benzene on the real clipboard for `scripts/e2e/office-paste.ps1`.
    ///   cargo test --lib ole::clipboard::tests::put_benzene_on_clipboard -- --ignored
    #[test]
    #[ignore = "overwrites the system clipboard"]
    fn put_benzene_on_clipboard() {
        let mol = benzene();
        let mut editor = chembuider_rs::ChemStructEditor::default();
        editor.molecule = mol.clone();
        let text = editor.copy_to_string().unwrap();
        set(&mol, None, &StyleConfig::default(), &text).unwrap();

        // The widget's paste reads our own format back from the flushed clipboard.
        let mut target = chembuider_rs::ChemStructEditor::default();
        assert!(target.paste_clipboard());
        assert_eq!(target.molecule.atoms.len(), 6);
        assert_eq!(target.molecule.bonds.len(), 6);
    }

    /// Pastes whatever structure is on the clipboard into an empty editor, as Ctrl+V does (e.g.
    /// after copying in ChemDraw), and prints how many atoms arrived.
    ///   cargo test --lib ole::clipboard::tests::paste_live_clipboard -- --ignored --nocapture
    #[test]
    #[ignore = "reads the system clipboard"]
    fn paste_live_clipboard() {
        let mut editor = chembuider_rs::ChemStructEditor::default();
        assert!(editor.paste_clipboard(), "no structure on the clipboard");
        eprintln!(
            "pasted {} atoms, {} bonds",
            editor.molecule.atoms.len(),
            editor.molecule.bonds.len()
        );
    }
}
