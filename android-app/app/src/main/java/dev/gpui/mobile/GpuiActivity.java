package dev.gpui.mobile;

import android.app.Activity;
import android.os.Bundle;
import android.util.Log;
import android.view.MotionEvent;
import android.view.Surface;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.widget.FrameLayout;

public final class GpuiActivity extends Activity implements SurfaceHolder.Callback {
    private static final String TAG = "MentenazGPUI";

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

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);

        Log.i(TAG, "onCreate: creating SurfaceView");
        surfaceView = new SurfaceView(this);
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
