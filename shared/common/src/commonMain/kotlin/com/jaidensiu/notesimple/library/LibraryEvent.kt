package com.jaidensiu.notesimple.library

sealed interface LibraryEvent {
    data class Opened(val id: String) : LibraryEvent
    data class Message(val text: String) : LibraryEvent

    /** Import found an existing copy; the UI asks whether to import again. */
    data class Duplicate(val path: String, val title: String?) : LibraryEvent

    /** Import refused a PDF that needs a password to open; those aren't supported. */
    data object PasswordProtected : LibraryEvent
}
