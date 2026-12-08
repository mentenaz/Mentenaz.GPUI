package dev.gpui.mobile;

import android.app.Activity;
import android.content.Context;
import android.os.Bundle;
import android.text.InputType;
import android.util.Log;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.Surface;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.View;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;
import android.widget.FrameLayout;
import java.lang.ref.WeakReference;

public final class GpuiActivity extends Activity implements SurfaceHolder.Callback {
    private static final String TAG = "MentenazGPUI";

    private static WeakReference<GpuiActivity> current = new WeakReference<>(null);

    private SurfaceView surfaceView;
    private boolean nativeStarted;

    static {
        System.loadLibrary("gpui_android_app");
    }

    private static native void nativeStart(int story);
    private static native void nativeSurfaceCreated(
        Surface surface,
        int width,
        int height,
        int densityDpi
    );
    private static native void nativeSurfaceDestroyed();
    private static native void nativeTouch(
        int action,
        int actionIndex,
        int[] pointerIds,
        float[] coordinates
    );
    private static native void nativeImeCommit(String text);
    private static native void nativeImeCompose(String text);
    private static native void nativeImeFinishComposing();
    private static native void nativeImeDelete(int before, int after);
    private static native void nativeKey(int keyCode);

    /** Called from the native render thread when a text field gains or loses focus. */
    @SuppressWarnings("unused")
    private static void setKeyboardVisible(boolean visible) {
        GpuiActivity activity = current.get();
        if (activity == null) return;

        activity.runOnUiThread(() -> {
            View view = activity.surfaceView;
            InputMethodManager keyboard = activity.getSystemService(InputMethodManager.class);
            if (visible) {
                view.requestFocus();
                keyboard.showSoftInput(view, 0);
            } else {
                keyboard.hideSoftInputFromWindow(view.getWindowToken(), 0);
            }
        });
    }

    /** The surface, made into a target for the soft keyboard. */
    private static final class TextSurfaceView extends SurfaceView {
        TextSurfaceView(Context context) {
            super(context);
            setFocusable(true);
            setFocusableInTouchMode(true);
        }

        @Override
        public boolean onCheckIsTextEditor() {
            return true;
        }

        @Override
        public InputConnection onCreateInputConnection(EditorInfo info) {
            // Suggestions are off because the keyboard cannot read the field's
            // text back, which autocorrect depends on.
            info.inputType = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
            info.imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI | EditorInfo.IME_FLAG_NO_FULLSCREEN;

            return new BaseInputConnection(this, false) {
                @Override
                public boolean commitText(CharSequence text, int newCursorPosition) {
                    nativeImeCommit(text.toString());
                    return true;
                }

                @Override
                public boolean setComposingText(CharSequence text, int newCursorPosition) {
                    nativeImeCompose(text.toString());
                    return true;
                }

                @Override
                public boolean finishComposingText() {
                    nativeImeFinishComposing();
                    return true;
                }

                @Override
                public boolean deleteSurroundingText(int beforeLength, int afterLength) {
                    nativeImeDelete(beforeLength, afterLength);
                    return true;
                }

                @Override
                public boolean performEditorAction(int actionCode) {
                    nativeKey(KeyEvent.KEYCODE_ENTER);
                    return true;
                }

                @Override
                public boolean sendKeyEvent(KeyEvent event) {
                    return dispatchKeyEvent(event);
                }
            };
        }

        @Override
        public boolean onKeyDown(int keyCode, KeyEvent event) {
            switch (keyCode) {
                case KeyEvent.KEYCODE_DEL:
                case KeyEvent.KEYCODE_FORWARD_DEL:
                case KeyEvent.KEYCODE_ENTER:
                case KeyEvent.KEYCODE_TAB:
                case KeyEvent.KEYCODE_ESCAPE:
                case KeyEvent.KEYCODE_DPAD_LEFT:
                case KeyEvent.KEYCODE_DPAD_RIGHT:
                case KeyEvent.KEYCODE_DPAD_UP:
                case KeyEvent.KEYCODE_DPAD_DOWN:
                    nativeKey(keyCode);
                    return true;
                default:
                    int character = event.getUnicodeChar();
                    if (character == 0) return super.onKeyDown(keyCode, event);
                    nativeImeCommit(new String(Character.toChars(character)));
                    return true;
            }
        }
    }

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);

        Log.i(TAG, "onCreate: creating SurfaceView");
        current = new WeakReference<>(this);
        surfaceView = new TextSurfaceView(this);
        surfaceView.getHolder().addCallback(this);
        surfaceView.setOnTouchListener((view, event) -> {
            forwardTouch(event);
            return true;
        });
        // Keep the surface clear of the status and navigation bars.
        FrameLayout root = new FrameLayout(this);
        root.setFitsSystemWindows(true);
        root.addView(surfaceView);
        setContentView(root);

        // Optional: `am start ... --ei story N` opens one story directly.
        nativeStart(getIntent().getIntExtra("story", -1));
        nativeStarted = true;
        Log.i(TAG, "onCreate: nativeStarted=true");

        Log.i(TAG, "GPUI native runtime started");
    }

    /** Forwards every pointer in view pixels; coordinates are x, y pairs. */
    private void forwardTouch(MotionEvent event) {
        int count = event.getPointerCount();
        int[] pointerIds = new int[count];
        float[] coordinates = new float[count * 2];

        for (int i = 0; i < count; i++) {
            pointerIds[i] = event.getPointerId(i);
            coordinates[i * 2] = event.getX(i);
            coordinates[i * 2 + 1] = event.getY(i);
        }

        nativeTouch(event.getActionMasked(), event.getActionIndex(), pointerIds, coordinates);
    }

    @Override
    public void surfaceCreated(SurfaceHolder holder) {
        Log.i(TAG, "CALLBACK: surfaceCreated; nativeStarted=" + nativeStarted);
        if (!nativeStarted) return;

        Surface surface = holder.getSurface();
        if (surface == null || !surface.isValid()) {
            Log.e(TAG, "Surface is not valid");
            return;
        }

        int width = surfaceView.getWidth();
        int height = surfaceView.getHeight();
        int densityDpi = getResources().getDisplayMetrics().densityDpi;

        nativeSurfaceCreated(surface, width, height, densityDpi);

        Log.i(TAG, "Native surface created: " + width + "x" + height);
    }

    @Override
    public void surfaceChanged(
        SurfaceHolder holder,
        int format,
        int width,
        int height
    ) {
        Log.i(TAG, "CALLBACK: surfaceChanged; nativeStarted=" + nativeStarted);

        if (!nativeStarted) return;

        int densityDpi = getResources().getDisplayMetrics().densityDpi;
        nativeSurfaceCreated(holder.getSurface(), width, height, densityDpi);

        Log.i(TAG, "Native surface changed: " + width + "x" + height);
    }

    @Override
    public void surfaceDestroyed(SurfaceHolder holder) {
        if (!nativeStarted) return;

        nativeSurfaceDestroyed();
        Log.i(TAG, "Native surface destroyed");
    }
}
