package dev.rustel.android;

import dev.gpui.mobile.GpuiInputActivity;

public final class RustelActivity extends GpuiInputActivity {
    @Override protected void onCreate(android.os.Bundle state) {
        android.util.Log.i("RustelAndroid", "activity_onCreate");
        try {
            android.system.Os.setenv("RUSTEL_CONFIG_DIR",
                new java.io.File(getFilesDir(), "config").getAbsolutePath(), true);
        } catch (android.system.ErrnoException error) {
            throw new IllegalStateException("Set private Rustel configuration directory", error);
        }
        super.onCreate(state);
        android.view.View decor = getWindow().getDecorView();
        decor.setOnApplyWindowInsetsListener((view, insets) -> {
            if (android.os.Build.VERSION.SDK_INT >= 30) {
                android.graphics.Insets safe = insets.getInsets(
                    android.view.WindowInsets.Type.systemBars() |
                    android.view.WindowInsets.Type.displayCutout() |
                    android.view.WindowInsets.Type.ime());
                updateNativeInsets(safe.top, safe.bottom, safe.left, safe.right);
            } else {
                updateNativeInsets(insets.getSystemWindowInsetTop(), insets.getSystemWindowInsetBottom(),
                    insets.getSystemWindowInsetLeft(), insets.getSystemWindowInsetRight());
            }
            return insets;
        });
        decor.requestApplyInsets();
    }
    @Override protected void onResume() {
        super.onResume();
        nativeForeground(true);
    }
    @Override protected void onPause() {
        nativeForeground(false);
        super.onPause();
    }
    private static native void nativeForeground(boolean foreground);
    private void updateNativeInsets(int top, int bottom, int left, int right) {
        float density = getResources().getDisplayMetrics().density;
        nativeInsets(top / density, bottom / density, left / density, right / density);
    }
    private static native void nativeInsets(float top, float bottom, float left, float right);
}
