package dev.rustel.android;

import dev.gpui.mobile.GpuiInputActivity;

public final class RustelActivity extends GpuiInputActivity {
    private final android.os.Handler playbackHandler = new android.os.Handler(android.os.Looper.getMainLooper());
    private boolean playbackRequested;
    private final Runnable playbackPoll = new Runnable() {
        @Override public void run() {
            syncPlaybackService();
            playbackHandler.postDelayed(this, 100);
        }
    };
    private void syncPlaybackService() {
        if (PlaybackService.nativePlaybackWanted()) {
            if (!playbackRequested) {
                playbackRequested = true;
                if (!PlaybackService.running) {
                    try { startForegroundService(new android.content.Intent(this, PlaybackService.class)); }
                    catch (RuntimeException error) {
                        playbackRequested = false;
                        PlaybackService.nativeAudioFocus(-2);
                        PlaybackService.nativeStopPlayback();
                        android.util.Log.e("RustelAndroid", "Start media playback service", error);
                    }
                }
            }
        } else {
            if (playbackRequested || PlaybackService.running)
                stopService(new android.content.Intent(this, PlaybackService.class));
            playbackRequested = false;
        }
    }
    @Override protected void onCreate(android.os.Bundle state) {
        android.util.Log.i("RustelAndroid", "activity_onCreate");
        try {
            android.system.Os.setenv("RUSTEL_CONFIG_DIR",
                new java.io.File(getFilesDir(), "config").getAbsolutePath(), true);
        } catch (android.system.ErrnoException error) {
            throw new IllegalStateException("Set private Rustel configuration directory", error);
        }
        super.onCreate(state);
        playbackHandler.post(playbackPoll);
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
        syncPlaybackService();
        nativeForeground(false);
        super.onPause();
    }
    @Override protected void onDestroy() {
        playbackHandler.removeCallbacks(playbackPoll);
        super.onDestroy();
    }
    private static native void nativeForeground(boolean foreground);
    private void updateNativeInsets(int top, int bottom, int left, int right) {
        float density = getResources().getDisplayMetrics().density;
        nativeInsets(top / density, bottom / density, left / density, right / density);
    }
    private static native void nativeInsets(float top, float bottom, float left, float right);
}
