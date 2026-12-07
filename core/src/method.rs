//! Method names of the JSON control-plane API (`api::call`). The Kotlin side mirrors these in `CoreMethod.kt`.

use serde::Deserialize;
use serde::de::IntoDeserializer;
use serde::de::value::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum Method {
    #[serde(rename = "init")]
    Init,
    #[serde(rename = "library.list")]
    LibraryList,
    #[serde(rename = "library.create")]
    LibraryCreate,
    #[serde(rename = "library.import_pdf")]
    LibraryImportPdf,
    #[serde(rename = "library.rename")]
    LibraryRename,
    #[serde(rename = "library.update")]
    LibraryUpdate,
    #[serde(rename = "library.trash")]
    LibraryTrash,
    #[serde(rename = "library.restore")]
    LibraryRestore,
    #[serde(rename = "library.purge")]
    LibraryPurge,
    #[serde(rename = "library.empty_trash")]
    LibraryEmptyTrash,
    #[serde(rename = "library.duplicate")]
    LibraryDuplicate,
    #[serde(rename = "library.search")]
    LibrarySearch,
    #[serde(rename = "library.reindex")]
    LibraryReindex,
    #[serde(rename = "library.storage")]
    LibraryStorage,
    #[serde(rename = "library.verify")]
    LibraryVerify,
    #[serde(rename = "library.export_archive")]
    LibraryExportArchive,
    #[serde(rename = "library.import_archive")]
    LibraryImportArchive,
    #[serde(rename = "library.backup")]
    LibraryBackup,
    #[serde(rename = "library.flush_all")]
    LibraryFlushAll,
    #[serde(rename = "job.status")]
    JobStatus,
    #[serde(rename = "job.cancel")]
    JobCancel,
    #[serde(rename = "settings.get")]
    SettingsGet,
    #[serde(rename = "settings.set")]
    SettingsSet,
    #[serde(rename = "nb.open")]
    NotebookOpen,
    #[serde(rename = "nb.close")]
    NotebookClose,
    #[serde(rename = "nb.flush")]
    NotebookFlush,
    #[serde(rename = "nb.state")]
    NotebookState,
    #[serde(rename = "nb.set_position")]
    NotebookSetPosition,
    #[serde(rename = "nb.edit")]
    NotebookEdit,
    #[serde(rename = "nb.undo")]
    NotebookUndo,
    #[serde(rename = "nb.redo")]
    NotebookRedo,
    #[serde(rename = "nb.gesture")]
    NotebookGesture,
    #[serde(rename = "nb.hide")]
    NotebookHide,
    #[serde(rename = "nb.objects")]
    NotebookObjects,
    #[serde(rename = "nb.add_stroke")]
    NotebookAddStroke,
    #[serde(rename = "nb.add_objects")]
    NotebookAddObjects,
    #[serde(rename = "nb.replace_objects")]
    NotebookReplaceObjects,
    #[serde(rename = "nb.erase")]
    NotebookErase,
    #[serde(rename = "nb.lasso")]
    NotebookLasso,
    #[serde(rename = "nb.bounds")]
    NotebookBounds,
    #[serde(rename = "nb.hit")]
    NotebookHit,
    #[serde(rename = "nb.transform")]
    NotebookTransform,
    #[serde(rename = "nb.recolor")]
    NotebookRecolor,
    #[serde(rename = "nb.delete_objects")]
    NotebookDeleteObjects,
    #[serde(rename = "nb.reorder")]
    NotebookReorder,
    #[serde(rename = "nb.duplicate_objects")]
    NotebookDuplicateObjects,
    #[serde(rename = "nb.copy")]
    NotebookCopy,
    #[serde(rename = "nb.paste")]
    NotebookPaste,
    #[serde(rename = "clipboard.has")]
    ClipboardHas,
    #[serde(rename = "nb.text_span")]
    NotebookTextSpan,
    #[serde(rename = "nb.text_markup")]
    NotebookTextMarkup,
    #[serde(rename = "nb.insert_image")]
    NotebookInsertImage,
    #[serde(rename = "nb.search")]
    NotebookSearch,
    #[serde(rename = "nb.outline")]
    NotebookOutline,
    #[serde(rename = "nb.insert_blank")]
    NotebookInsertBlank,
    #[serde(rename = "nb.duplicate_pages")]
    NotebookDuplicatePages,
    #[serde(rename = "nb.add_pdf")]
    NotebookAddPdf,
    #[serde(rename = "nb.copy_pages_to")]
    NotebookCopyPagesTo,
    #[serde(rename = "nb.export_pdf")]
    NotebookExportPdf,
    #[serde(rename = "nb.export_images")]
    NotebookExportImages,
    #[serde(rename = "geometry.recognize")]
    GeometryRecognize,
}

impl Method {
    /// `None` for a name the core doesn't know.
    pub fn parse(wire: &str) -> Option<Self> {
        Self::deserialize(IntoDeserializer::<Error>::into_deserializer(wire)).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::Method;

    #[test]
    fn parses_wire_names() {
        assert_eq!(Method::parse("library.purge"), Some(Method::LibraryPurge));
        assert_eq!(Method::parse("nb.add_stroke"), Some(Method::NotebookAddStroke));
        assert_eq!(Method::parse("library.nope"), None);
    }
}
