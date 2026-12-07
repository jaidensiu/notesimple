package com.jaidensiu.notesimple.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.unit.dp

/** Eraser glyph (Material Design Icons "eraser", Apache-2.0); Material Icons has none. */
val EraserIcon: ImageVector = ImageVector.Builder("Eraser", 24.dp, 24.dp, 24f, 24f).addPath(
    pathData = addPathNodes(
        "M16.24,3.56L21.19,8.5C21.97,9.29 21.97,10.55 21.19,11.34L12,20.53C10.44,22.09 7.91,22.09 6.34,20.53L2.81,17" +
            "C2.03,16.21 2.03,14.95 2.81,14.16L13.41,3.56C14.2,2.78 15.46,2.78 16.24,3.56M4.22,15.58L7.76,19.11" +
            "C8.54,19.9 9.8,19.9 10.59,19.11L14.12,15.58L9.17,10.63L4.22,15.58Z",
    ),
    fill = SolidColor(Color.Black),
).build()

/** Pointing hand (Material "touch_app" minus its tap ripple, Apache-2.0) and the scribble it drew: fingers draw. */
val FingerDrawIcon: ImageVector = ImageVector.Builder("FingerDraw", 24.dp, 24.dp, 24f, 24f)
    .addPath(
        pathData = addPathNodes(
            "M18.84,15.87l-4.54,-2.26c-0.17,-0.07 -0.35,-0.11 -0.54,-0.11H13v-6C13,6.67 12.33,6 11.5,6S10,6.67 10,7.5" +
                "v10.74l-3.43,-0.72c-0.08,-0.01 -0.15,-0.03 -0.24,-0.03 -0.31,0 -0.59,0.13 -0.79,0.33l-0.79,0.8 " +
                "4.94,4.94c0.27,0.27 0.65,0.44 1.06,0.44h6.79c0.75,0 1.33,-0.55 1.44,-1.28l0.75,-5.27" +
                "c0.01,-0.07 0.02,-0.14 0.02,-0.2 0,-0.62 -0.38,-1.16 -0.91,-1.38z",
        ),
        fill = SolidColor(Color.Black),
    )
    .addPath(
        // the line it leaves behind, ending at the fingertip
        pathData = addPathNodes("M2.5,7.5C4,3 6,9 8,4.5C9,2.5 10.5,3 11.5,5"),
        stroke = SolidColor(Color.Black),
        strokeLineWidth = 1.7f,
        strokeLineCap = StrokeCap.Round,
    )
    .build()

/** Dashed loop: lasso selection outlined by the drawn loop. */
val LassoLoopIcon: ImageVector = dashedIcon(
    "LassoLoop",
    "M20.33,13.29A8.5,6.5 0,0 1,18.66,16.04M14.70,18.16A8.5,6.5 0,0 1,10.75,18.43" +
        "M6.37,16.87A8.5,6.5 0,0 1,4.09,14.39M3.67,10.71A8.5,6.5 0,0 1,5.34,7.96" +
        "M9.30,5.84A8.5,6.5 0,0 1,13.25,5.57M17.63,7.13A8.5,6.5 0,0 1,19.91,9.61",
)

/** Dashed box: lasso selection outlined by the box around the ink. */
val LassoBoxIcon: ImageVector = dashedIcon(
    "LassoBox",
    "M4,7.3V5.5H5.8M18.2,5.5H20V7.3M20,16.7V18.5H18.2M5.8,18.5H4V16.7M11.1,5.5H12.9" +
        "M11.1,18.5H12.9M4,11.1V12.9M20,11.1V12.9",
)

private fun dashedIcon(name: String, path: String): ImageVector = ImageVector.Builder(name, 24.dp, 24.dp, 24f, 24f)
    .addPath(
        pathData = addPathNodes(path),
        stroke = SolidColor(Color.Black),
        strokeLineWidth = 2f,
        strokeLineCap = StrokeCap.Round,
    )
    .build()
