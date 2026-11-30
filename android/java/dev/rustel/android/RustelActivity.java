package dev.rustel.android;

import dev.gpui.mobile.GpuiInputActivity;

public final class RustelActivity extends GpuiInputActivity {
    @Override protected void onCreate(android.os.Bundle state) {
        android.util.Log.i("RustelAndroid", "activity_onCreate");
        super.onCreate(state);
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
}
