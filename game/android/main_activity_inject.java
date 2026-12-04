// Injected into miniquad 0.4.11's java/MainActivity.java by cargo-quad-apk's
// preprocessor (mechanism documented in ../quad.toml). Slots used here:
//
//   IMPORTS                                — extra java imports
//   MAIN_ACTIVITY_BODY                     — members inside MainActivity
//   RESIZING_LAYOUT_BODY                   — members inside ResizingLayout
//   RESIZING_LAYOUT_ON_APPLY_WINDOW_INSETS — preamble of onApplyWindowInsets
//
// Verified against miniquad 0.4.11 java/MainActivity.java (the exact bytes CI
// compiles): the template already imports KeyEvent / WindowInsets / Insets /
// Build, defines its own onBackPressed() that calls super.onBackPressed()
// (which finishes the activity), and ResizingLayout.onApplyWindowInsets pads
// only WindowInsets.Type.systemBars() (plus the IME bottom inset).

//% IMPORTS

import android.view.DisplayCutout;

//% END

//% MAIN_ACTIVITY_BODY

/**
 * Keep the system Back button/gesture inside the game instead of exiting it.
 *
 * miniquad's own onBackPressed() below calls super.onBackPressed(), which
 * finishes the activity — catastrophic mid-match. It cannot be redefined here
 * (duplicate method = javac error), so we intercept back keys one step
 * earlier: MainActivity.dispatchKeyEvent. KEYCODE_BACK events are forwarded
 * to the QuadSurface (whose OnKeyListener consumes every key event and calls
 * QuadNative.surfaceOnKeyDown/Up), which miniquad translates to
 * KeyCode::Back for the Rust event loop — and we consume the event so the
 * activity's default back handling never runs. The game pauses / navigates
 * on KeyCode::Back; a second Back on the app root (Welcome) within the arm
 * window exits (see app.rs) — a single stray Back never exits.
 *
 * Predictive back is disabled via android:enableOnBackInvokedCallback="false"
 * in the AndroidManifest.xml (set in game/Cargo.toml application_attributes),
 * so Android 13+ gesture navigation delivers KEYCODE_BACK through the legacy
 * KeyEvent path only, without predictive back preemption.
 */
@Override
public boolean dispatchKeyEvent(KeyEvent event) {
    if (event.getKeyCode() == KeyEvent.KEYCODE_BACK) {
        if (view != null) {
            view.dispatchKeyEvent(event);
        }
        return true;
    }
    return super.dispatchKeyEvent(event);
}

//% END

//% RESIZING_LAYOUT_BODY

/**
 * Display-cutout padding on top of the systemBars padding that
 * onApplyWindowInsets applies, so the HUD/title never sit under the notch on
 * 19.5:9 phones.
 *
 * The injected code in RESIZING_LAYOUT_ON_APPLY_WINDOW_INSETS runs BEFORE the
 * template's own `v.setPadding(sysInsets...)` pass, so the cutout contribution
 * is carried in these fields and added by this setPadding override — the only
 * interception point that survives the default padding pass. In immersive
 * fullscreen the system-bar insets are ~0, so this adds pure cutout padding;
 * on devices without a notch the cutout insets are 0 and nothing changes.
 */
private int cutoutLeft = 0;
private int cutoutTop = 0;
private int cutoutRight = 0;
private int cutoutBottom = 0;

@Override
public void setPadding(int left, int top, int right, int bottom) {
    super.setPadding(
        left + cutoutLeft,
        top + cutoutTop,
        right + cutoutRight,
        bottom + cutoutBottom
    );
}

//% END

//% RESIZING_LAYOUT_ON_APPLY_WINDOW_INSETS

// Record display-cutout insets (runs before the template's systemBars-only
// setPadding pass; see the setPadding override in RESIZING_LAYOUT_BODY).
// WindowInsets.Type.* requires API 30; getDisplayCutout() exists since 28.
if (Build.VERSION.SDK_INT >= 30) {
    Insets cutoutInsets = insets.getInsets(WindowInsets.Type.displayCutout());
    cutoutLeft = cutoutInsets.left;
    cutoutTop = cutoutInsets.top;
    cutoutRight = cutoutInsets.right;
    cutoutBottom = cutoutInsets.bottom;
} else if (Build.VERSION.SDK_INT >= 28) {
    // getDisplayCutout() returns a DisplayCutout, not a Rect; its safe insets
    // are the same values that WindowInsets.Type.displayCutout() yields on 30+.
    DisplayCutout cutout = insets.getDisplayCutout();
    if (cutout != null) {
        cutoutLeft = cutout.getSafeInsetLeft();
        cutoutTop = cutout.getSafeInsetTop();
        cutoutRight = cutout.getSafeInsetRight();
        cutoutBottom = cutout.getSafeInsetBottom();
    }
}

//% END
