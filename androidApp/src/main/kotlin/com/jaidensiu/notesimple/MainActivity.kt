package com.jaidensiu.notesimple

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import com.jaidensiu.notesimple.ui.App

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        // fully transparent nav bar (no gray scrim on 3-button nav): every screen pads itself for the insets
        window.isNavigationBarContrastEnforced = false
        val graph = (application as NotesimpleApp).graph
        setContent { App(graph) }
    }
}
