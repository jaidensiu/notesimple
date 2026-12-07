package com.jaidensiu.notesimple.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicSecureTextField
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.KeyboardActionHandler
import androidx.compose.foundation.text.input.TextFieldDecorator
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalRippleConfiguration
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupPositionProvider
import androidx.compose.ui.window.PopupProperties
import kotlinx.coroutines.delay
import kotlin.time.Duration.Companion.milliseconds

// ------------------------------------------------------------------ tokens

/** App palette. Neutral "paper" tones on purpose, so the app reads as itself on both platforms. */
@Immutable
class NotesimpleColors(
    val bg: Color,
    val surface: Color,
    /** Control fills: search field, segmented track, pressed chips. */
    val fill: Color,
    val hairline: Color,
    val text: Color,
    val textSecondary: Color,
    val accent: Color,
    val accentSoft: Color,
    val danger: Color,
    /** Behind the pages in a notebook. */
    val canvas: Color,
    /** Snackbars and badges. */
    val inverse: Color,
    val onInverse: Color,
    val scrim: Color,
    val dark: Boolean,
)

private val LightColors = NotesimpleColors(
    bg = Color(0xFFF7F6F3),
    surface = Color(0xFFFFFFFF),
    fill = Color(0x0F1C1B18),
    hairline = Color(0x1A1C1B18),
    text = Color(0xFF1C1B18),
    textSecondary = Color(0xFF77736B),
    accent = Color(0xFF2F5BEA),
    accentSoft = Color(0x1F2F5BEA),
    danger = Color(0xFFD93A2B),
    canvas = Color(0xFFE9E7E2),
    inverse = Color(0xF01C1B18),
    onInverse = Color(0xFFF7F6F3),
    scrim = Color(0x52000000),
    dark = false,
)

private val DarkColors = NotesimpleColors(
    bg = Color(0xFF121212),
    surface = Color(0xFF1E1E1F),
    fill = Color(0x1AFFFFFF),
    hairline = Color(0x24FFFFFF),
    text = Color(0xFFF2F1EE),
    textSecondary = Color(0xFF9C9891),
    accent = Color(0xFF7B9BFF),
    accentSoft = Color(0x297B9BFF),
    danger = Color(0xFFFF6B5E),
    canvas = Color(0xFF0B0B0B),
    inverse = Color(0xF0F2F1EE),
    onInverse = Color(0xFF1C1B18),
    scrim = Color(0x8C000000),
    dark = true,
)

val LocalNotesimpleColors = staticCompositionLocalOf { LightColors }

object NotesimpleTheme {
    val colors: NotesimpleColors @Composable get() = LocalNotesimpleColors.current
}

private val NotesimpleTypography = Typography().let { t ->
    fun s(size: Int, line: Int, weight: FontWeight, tracking: Double = 0.0) =
        TextStyle(fontSize = size.sp, lineHeight = line.sp, fontWeight = weight, letterSpacing = tracking.sp)
    t.copy(
        displaySmall = s(32, 38, FontWeight.Bold, -0.6),
        headlineSmall = s(24, 30, FontWeight.SemiBold, -0.3),
        titleLarge = s(20, 26, FontWeight.SemiBold, -0.2),
        titleMedium = s(17, 22, FontWeight.SemiBold, -0.2),
        titleSmall = s(15, 20, FontWeight.SemiBold, -0.1),
        bodyLarge = s(17, 23, FontWeight.Normal, -0.2),
        bodyMedium = s(15, 21, FontWeight.Normal, -0.1),
        bodySmall = s(13, 18, FontWeight.Normal),
        labelLarge = s(15, 20, FontWeight.Medium, -0.1),
        labelMedium = s(13, 18, FontWeight.Medium),
        labelSmall = s(11, 14, FontWeight.Medium, 0.1),
    )
}

/** Our palette, also mapped onto Material so the few stock components left (menus, spinners) match. */
@Composable
fun NotesimpleTheme(content: @Composable () -> Unit) {
    val c = if (isSystemInDarkTheme()) DarkColors else LightColors
    val scheme = if (c.dark) {
        darkColorScheme(
            primary = c.accent, onPrimary = Color.White, background = c.bg, onBackground = c.text,
            surface = c.surface, onSurface = c.text, onSurfaceVariant = c.textSecondary,
            surfaceTint = Color.Transparent,
            surfaceContainer = c.surface, surfaceContainerHigh = c.surface, surfaceContainerHighest = c.surface,
            outline = c.hairline, outlineVariant = c.hairline, error = c.danger,
        )
    } else {
        lightColorScheme(
            primary = c.accent, onPrimary = Color.White, background = c.bg, onBackground = c.text,
            surface = c.surface, onSurface = c.text, onSurfaceVariant = c.textSecondary,
            surfaceTint = Color.Transparent,
            surfaceContainer = c.surface, surfaceContainerHigh = c.surface, surfaceContainerHighest = c.surface,
            outline = c.hairline, outlineVariant = c.hairline, error = c.danger,
        )
    }
    // no Material ripples on any platform (they look foreign on iOS): our controls dim and scale on press
    CompositionLocalProvider(LocalNotesimpleColors provides c, LocalRippleConfiguration provides null) {
        MaterialTheme(colorScheme = scheme, typography = NotesimpleTypography, content = content)
    }
}

// ------------------------------------------------------------------ primitives

/**
 * System bars and display cutout, without the keyboard. Screens pad with this, so the keyboard closing (e.g. after
 * a dialog) doesn't relayout the whole screen every frame of its animation.
 */
val ChromeInsets: WindowInsets
    @Composable get() = WindowInsets.systemBars.union(WindowInsets.displayCutout)

/** Shared motion: quick, critically damped springs (no bounce), the feel of native iOS / Android UI. */
object Motion {
    fun <T> standard() = spring<T>(dampingRatio = Spring.DampingRatioNoBouncy, stiffness = 500f)
    fun <T> gentle() = spring<T>(dampingRatio = Spring.DampingRatioNoBouncy, stiffness = Spring.StiffnessMediumLow)
}

/**
 * Tap (and optional long-press) with press feedback instead of a ripple: dims at once on touch-down and eases
 * back on release, with an optional slight shrink ([pressScale]) for big targets like cards.
 */
@Composable
fun Modifier.pressable(
    enabled: Boolean = true,
    label: String? = null,
    pressScale: Float = 1f,
    onLongClick: (() -> Unit)? = null,
    onClick: () -> Unit,
): Modifier {
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val alpha by animateFloatAsState(
        if (!enabled) {
            0.35f
        } else if (pressed) {
            0.55f
        } else {
            1f
        },
        if (pressed) tween(60) else tween(240),
    )
    val scale by animateFloatAsState(if (pressed) pressScale else 1f, Motion.standard())
    return this
        .graphicsLayer {
            this.alpha = alpha
            scaleX = scale
            scaleY = scale
        }
        .combinedClickable(
            interactionSource = source,
            indication = null,
            enabled = enabled,
            onClickLabel = label,
            role = Role.Button,
            onLongClick = onLongClick,
            onClick = onClick,
        )
}

/**
 * A raised card or bar: soft shadow, surface fill, hairline edge. Fade it with [alpha], not an outer fade: an outer
 * fade draws offscreen clipped to the bounds, cutting off the shadow until it ends.
 */
@Composable
fun Modifier.floating(shape: Shape = RoundedCornerShape(22.dp), elevation: Dp = 10.dp, alpha: Float = 1f): Modifier =
    this
        .shadow(
            elevation,
            shape,
            ambientColor = Color.Black.copy(alpha = 0.10f * alpha),
            spotColor = Color.Black.copy(alpha = 0.18f * alpha),
        )
        .graphicsLayer { this.alpha = alpha }
        .clip(shape)
        .background(NotesimpleTheme.colors.surface)
        .border(0.5.dp, NotesimpleTheme.colors.hairline, shape)

@Composable
fun IconBtn(
    icon: ImageVector,
    label: String,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    selected: Boolean = false,
    tint: Color? = null,
    size: Dp = 40.dp,
    onClick: () -> Unit,
) {
    val bg by animateColorAsState(
        if (selected) NotesimpleTheme.colors.accentSoft else NotesimpleTheme.colors.accentSoft.copy(alpha = 0f),
        tween(180),
    )
    val fg by animateColorAsState(
        tint ?: if (selected) NotesimpleTheme.colors.accent else NotesimpleTheme.colors.text,
        tween(180),
    )
    Box(
        modifier = modifier
            .size(size)
            .clip(CircleShape)
            .background(bg)
            .pressable(enabled = enabled, label = label, onClick = onClick)
            .semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) {
        Icon(icon, null, Modifier.size(size * 0.55f), tint = fg)
    }
}

enum class PillStyle { Primary, Secondary, Plain, Danger }

@Composable
fun PillButton(
    text: String,
    modifier: Modifier = Modifier,
    icon: ImageVector? = null,
    style: PillStyle = PillStyle.Secondary,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    val (bg, fg) = when (style) {
        PillStyle.Primary -> NotesimpleTheme.colors.accent to Color.White
        PillStyle.Secondary -> NotesimpleTheme.colors.fill to NotesimpleTheme.colors.text
        PillStyle.Plain -> Color.Transparent to NotesimpleTheme.colors.accent
        PillStyle.Danger -> Color.Transparent to NotesimpleTheme.colors.danger
    }
    Row(
        modifier = modifier
            .heightIn(min = 38.dp)
            .clip(CircleShape)
            .background(bg)
            .pressable(enabled = enabled, pressScale = 0.96f, onClick = onClick)
            .padding(horizontal = if (style == PillStyle.Plain || style == PillStyle.Danger) 10.dp else 16.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        if (icon != null) Icon(icon, null, Modifier.size(18.dp), tint = fg)
        Text(
            text,
            color = fg,
            style = MaterialTheme.typography.labelLarge.copy(fontWeight = FontWeight.SemiBold),
            maxLines = 1,
        )
    }
}

/** The last non-null [value], so exit animations keep showing content after the source goes null. */
@Composable
fun <T : Any> rememberLast(value: T?): T? {
    val holder = remember { arrayOfNulls<Any>(1) } // plain holder: no state write during composition
    if (value != null) holder[0] = value
    @Suppress("UNCHECKED_CAST")
    return value ?: holder[0] as T?
}

@Composable
fun VDivider() = Box(
    modifier = Modifier
        .padding(horizontal = 4.dp)
        .width(1.dp)
        .height(22.dp)
        .background(NotesimpleTheme.colors.hairline),
)

/** iOS-style segmented control, drawn by us so it looks the same everywhere. The thumb is inset 2dp, concentric. */
@Composable
fun Segmented(
    options: List<String>,
    selected: Int,
    modifier: Modifier = Modifier,
    radius: Dp = 10.dp,
    onSelect: (Int) -> Unit,
) {
    val thumb = RoundedCornerShape(radius - 2.dp)
    BoxWithConstraints(
        modifier = modifier
            .height(36.dp)
            .clip(RoundedCornerShape(radius))
            .background(NotesimpleTheme.colors.fill)
            .padding(2.dp),
    ) {
        val segment = maxWidth / options.size.coerceAtLeast(1)
        // the thumb slides between segments, like UISegmentedControl
        val x by animateDpAsState(segment * selected.coerceAtLeast(0), Motion.gentle())
        Box(
            modifier = Modifier
                .offset(x = x)
                .width(segment)
                .fillMaxHeight()
                .shadow(1.dp, thumb)
                .clip(thumb)
                .background(NotesimpleTheme.colors.surface),
        )
        Row(Modifier.fillMaxSize()) {
            options.forEachIndexed { i, label ->
                val on = i == selected
                val color by animateColorAsState(
                    if (on) NotesimpleTheme.colors.text else NotesimpleTheme.colors.textSecondary,
                    tween(180),
                )
                Box(
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxHeight()
                        .pressable(label = label) {
                            onSelect(i)
                        },
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        label,
                        style = MaterialTheme.typography.labelMedium.copy(
                            fontWeight = if (on) FontWeight.SemiBold else FontWeight.Medium,
                        ),
                        color = color,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        }
    }
}

@Composable
fun SearchField(state: TextFieldState, placeholder: String, modifier: Modifier = Modifier) {
    val keyboard = LocalSoftwareKeyboardController.current
    BasicTextField(
        state = state,
        lineLimits = TextFieldLineLimits.SingleLine,
        textStyle = MaterialTheme.typography.bodyLarge.copy(color = NotesimpleTheme.colors.text),
        cursorBrush = SolidColor(NotesimpleTheme.colors.accent),
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        onKeyboardAction = { keyboard?.hide() },
        modifier = modifier,
        decorator = TextFieldDecorator { inner ->
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(40.dp)
                    .clip(RoundedCornerShape(12.dp))
                    .background(NotesimpleTheme.colors.fill)
                    .padding(start = 10.dp, end = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(Icons.Rounded.Search, null, Modifier.size(20.dp), tint = NotesimpleTheme.colors.textSecondary)
                Spacer(Modifier.width(8.dp))
                Box(Modifier.weight(1f)) {
                    if (state.text.isEmpty()) {
                        Text(
                            placeholder,
                            style = MaterialTheme.typography.bodyLarge,
                            color = NotesimpleTheme.colors.textSecondary,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    inner()
                }
                if (state.text.isNotEmpty()) {
                    IconBtn(
                        Icons.Rounded.Close,
                        "Clear search",
                        size = 32.dp,
                        tint = NotesimpleTheme.colors.textSecondary,
                    ) {
                        state.clearText()
                    }
                }
            }
        },
    )
}

/** Single-line field. The keyboard's done key runs [onDone], or just closes the keyboard when there is none. */
@Composable
fun NotesimpleTextField(
    state: TextFieldState,
    modifier: Modifier = Modifier,
    placeholder: String = "",
    password: Boolean = false,
    autoFocus: Boolean = false,
    onDone: (() -> Unit)? = null,
) {
    val focus = remember { FocusRequester() }
    val keyboard = LocalSoftwareKeyboardController.current
    val focusManager = LocalFocusManager.current
    val done = KeyboardActionHandler {
        if (onDone != null) {
            onDone()
        } else {
            keyboard?.hide()
            focusManager.clearFocus()
        }
    }
    val decorator = TextFieldDecorator { inner ->
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .height(46.dp)
                .clip(RoundedCornerShape(12.dp))
                .background(NotesimpleTheme.colors.fill)
                .padding(horizontal = 14.dp),
            contentAlignment = Alignment.CenterStart,
        ) {
            if (state.text.isEmpty()) {
                Text(
                    placeholder,
                    style = MaterialTheme.typography.bodyLarge,
                    color = NotesimpleTheme.colors.textSecondary,
                    maxLines = 1,
                )
            }
            inner()
        }
    }
    val fieldModifier = modifier.fillMaxWidth().focusRequester(focus)
    val textStyle = MaterialTheme.typography.bodyLarge.copy(color = NotesimpleTheme.colors.text)
    if (password) {
        BasicSecureTextField(
            state = state,
            modifier = fieldModifier,
            textStyle = textStyle,
            cursorBrush = SolidColor(NotesimpleTheme.colors.accent),
            keyboardOptions = KeyboardOptions(
                autoCorrectEnabled = false,
                keyboardType = KeyboardType.Password,
                imeAction = ImeAction.Done,
            ),
            onKeyboardAction = done,
            decorator = decorator,
        )
    } else {
        BasicTextField(
            state = state,
            modifier = fieldModifier,
            lineLimits = TextFieldLineLimits.SingleLine,
            textStyle = textStyle,
            cursorBrush = SolidColor(NotesimpleTheme.colors.accent),
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
            onKeyboardAction = done,
            decorator = decorator,
        )
    }
    // after the dialog's entrance: bringing the keyboard up mid-animation stalls the main thread on iOS
    if (autoFocus) {
        LaunchedEffect(Unit) {
            delay(300.milliseconds)
            focus.requestFocus()
        }
    }
}

/** Centered card dialog. [actions] go bottom-right; use [DialogAction]. */
@Composable
fun NotesimpleDialog(
    onDismiss: () -> Unit,
    title: String,
    message: String? = null,
    actions: @Composable RowScope.() -> Unit,
    content: (@Composable ColumnScope.() -> Unit)? = null,
) {
    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Column(
            modifier = Modifier
                .padding(24.dp)
                .widthIn(max = 420.dp)
                .fillMaxWidth()
                .floating(RoundedCornerShape(22.dp), elevation = 24.dp)
                .padding(start = 22.dp, end = 14.dp, top = 22.dp, bottom = 10.dp),
        ) {
            Text(
                title,
                style = MaterialTheme.typography.titleMedium,
                color = NotesimpleTheme.colors.text,
                modifier = Modifier.padding(end = 8.dp),
            )
            // scrolls when the keyboard squeezes the dialog, so the buttons below stay visible
            Column(
                modifier = Modifier
                    .weight(1f, fill = false)
                    .verticalScroll(rememberScrollState()),
            ) {
                if (message != null) {
                    Spacer(Modifier.height(6.dp))
                    Text(
                        message,
                        style = MaterialTheme.typography.bodyMedium,
                        color = NotesimpleTheme.colors.textSecondary,
                        modifier = Modifier.padding(end = 8.dp),
                    )
                }
                if (content != null) {
                    Spacer(Modifier.height(16.dp))
                    Column(
                        Modifier.padding(end = 8.dp),
                        verticalArrangement = Arrangement.spacedBy(12.dp),
                        content = content,
                    )
                }
            }
            Spacer(Modifier.height(14.dp))
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(4.dp, Alignment.End),
                verticalAlignment = Alignment.CenterVertically,
                content = actions,
            )
        }
    }
}

@Composable
fun DialogAction(
    text: String,
    primary: Boolean = false,
    destructive: Boolean = false,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    val keyboard = LocalSoftwareKeyboardController.current
    Box(
        modifier = Modifier
            .heightIn(min = 44.dp)
            .clip(RoundedCornerShape(10.dp))
            // keyboard down first, so it leaves with the dialog instead of after it (UIKit logs a snapshot warning)
            .pressable(enabled = enabled) {
                keyboard?.hide()
                onClick()
            }
            .padding(horizontal = 12.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text,
            color = if (destructive) NotesimpleTheme.colors.danger else NotesimpleTheme.colors.accent,
            style = MaterialTheme.typography.labelLarge.copy(
                fontWeight = if (primary ||
                    destructive
                ) {
                    FontWeight.SemiBold
                } else {
                    FontWeight.Medium
                },
            ),
        )
    }
}

/**
 * Pop-up menu anchored to the composable it's declared in (put both in a Box). Our own instead of Material's:
 * a soft, wide shadow, rows with the icon on the trailing side, and a quick scale-and-fade from the anchor.
 */
@Composable
fun NotesimpleMenu(expanded: Boolean, onDismiss: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    val state = remember { MutableTransitionState(false) }
    state.targetState = expanded
    if (!state.currentState && !state.targetState && state.isIdle) return
    val density = LocalDensity.current
    val safe = WindowInsets.safeDrawing.asPaddingValues()
    val origin = remember { mutableStateOf(TransformOrigin(1f, 0f)) }
    val provider = remember(density, safe) {
        with(density) {
            MenuPosition(
                shadowPad = MenuShadowPad.roundToPx(),
                gap = 4.dp.roundToPx(),
                margin = 8.dp.roundToPx(),
                top = safe.calculateTopPadding().roundToPx(),
                bottom = safe.calculateBottomPadding().roundToPx(),
                origin = origin,
            )
        }
    }
    Popup(
        popupPositionProvider = provider,
        onDismissRequest = onDismiss,
        properties = PopupProperties(focusable = true, clippingEnabled = false),
    ) {
        AnimatedVisibility(
            visibleState = state,
            enter = fadeIn(
                tween(120),
            ) + scaleIn(Motion.standard(), initialScale = 0.9f, transformOrigin = origin.value),
            exit = fadeOut(tween(110)) + scaleOut(tween(110), targetScale = 0.96f, transformOrigin = origin.value),
        ) {
            // room around the card so the popup window doesn't clip the shadow
            Box(Modifier.padding(MenuShadowPad)) {
                Column(
                    modifier = Modifier
                        .width(IntrinsicSize.Max)
                        .widthIn(min = 220.dp, max = 300.dp)
                        // wide, faint shadow: depth without the dark halo of a tight one
                        .shadow(
                            24.dp,
                            MenuShape,
                            ambientColor = Color.Black.copy(alpha = if (NotesimpleTheme.colors.dark) 0.5f else 0.10f),
                            spotColor = Color.Black.copy(alpha = if (NotesimpleTheme.colors.dark) 0.5f else 0.10f),
                        )
                        .clip(MenuShape)
                        .background(NotesimpleTheme.colors.surface)
                        .border(0.5.dp, NotesimpleTheme.colors.hairline, MenuShape)
                        .padding(vertical = 6.dp),
                    content = content,
                )
            }
        }
    }
}

private val MenuShape = RoundedCornerShape(16.dp)
private val MenuShadowPad = 20.dp

/** Below the anchor (above if it doesn't fit), aligned to whichever anchor edge keeps it on screen. */
private class MenuPosition(
    private val shadowPad: Int,
    private val gap: Int,
    private val margin: Int,
    private val top: Int,
    private val bottom: Int,
    private val origin: androidx.compose.runtime.MutableState<TransformOrigin>,
) : PopupPositionProvider {
    override fun calculatePosition(
        anchorBounds: IntRect,
        windowSize: IntSize,
        layoutDirection: LayoutDirection,
        popupContentSize: IntSize,
    ): IntOffset {
        val w = popupContentSize.width
        val h = popupContentSize.height
        val alignEnd = anchorBounds.center.x > windowSize.width / 2
        val rawX = if (alignEnd) anchorBounds.right - w + shadowPad else anchorBounds.left - shadowPad
        val x = rawX.coerceIn(
            margin - shadowPad,
            (windowSize.width - margin - w + shadowPad).coerceAtLeast(
                margin - shadowPad,
            ),
        )
        val below = anchorBounds.bottom + gap - shadowPad
        val fitsBelow = below + h - shadowPad <= windowSize.height - bottom - margin
        val y = if (fitsBelow) {
            below
        } else {
            (anchorBounds.top - gap - h + shadowPad).coerceAtLeast(
                top + margin - shadowPad,
            )
        }
        val o = TransformOrigin(if (alignEnd) 1f else 0f, if (fitsBelow) 0f else 1f)
        if (origin.value != o) origin.value = o
        return IntOffset(x, y)
    }
}

@Composable
fun NotesimpleMenuItem(
    text: String,
    icon: ImageVector? = null,
    destructive: Boolean = false,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    val color = when {
        !enabled -> NotesimpleTheme.colors.textSecondary.copy(alpha = 0.5f)
        destructive -> NotesimpleTheme.colors.danger
        else -> NotesimpleTheme.colors.text
    }
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val highlight by animateColorAsState(
        if (pressed) NotesimpleTheme.colors.fill else NotesimpleTheme.colors.fill.copy(alpha = 0f),
        if (pressed) tween(40) else tween(200),
    )
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 44.dp)
            .padding(horizontal = 6.dp)
            .clip(RoundedCornerShape(10.dp))
            .background(highlight)
            .clickable(
                interactionSource = source,
                indication = null,
                enabled = enabled,
                role = Role.Button,
                onClick = onClick,
            )
            .padding(start = 12.dp, end = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text,
            modifier = Modifier
                .weight(1f)
                .padding(end = 16.dp),
            style = MaterialTheme.typography.bodyLarge,
            color = color,
            maxLines = 1,
        )
        if (icon != null) Icon(icon, null, Modifier.size(20.dp), tint = color)
    }
}

/** Separates groups (e.g. destructive actions) in an [NotesimpleMenu]. */
@Composable
fun NotesimpleMenuDivider() = Box(
    modifier = Modifier
        .padding(vertical = 5.dp)
        .fillMaxWidth()
        .height(0.5.dp)
        .background(NotesimpleTheme.colors.hairline),
)

@Composable
fun NotesimpleSnackbarHost(state: SnackbarHostState, modifier: Modifier = Modifier) {
    SnackbarHost(state, modifier) { data ->
        Box(
            modifier = Modifier
                .padding(horizontal = 16.dp)
                .widthIn(max = 520.dp)
                .shadow(12.dp, RoundedCornerShape(16.dp))
                .clip(RoundedCornerShape(16.dp))
                .background(NotesimpleTheme.colors.inverse)
                .pressable(label = "Dismiss") { data.dismiss() }
                .padding(horizontal = 18.dp, vertical = 14.dp),
        ) {
            Text(
                data.visuals.message,
                color = NotesimpleTheme.colors.onInverse,
                style = MaterialTheme.typography.bodyMedium,
            )
        }
    }
}
