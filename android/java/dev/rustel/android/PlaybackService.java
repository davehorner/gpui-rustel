package dev.rustel.android;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.ServiceInfo;
import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioManager;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.PowerManager;

/** Keeps the in-process native audio engine alive independently of the visible surface. */
public final class PlaybackService extends Service {
    private static final String CHANNEL = "rustel-playback";
    private static final String STOP = "dev.rustel.android.STOP_PLAYBACK";
    private static final int NOTIFICATION = 1001;
    public static volatile boolean running;
    static { System.loadLibrary("gpui_rustel_android"); }

    public static native boolean nativePlaybackWanted();
    public static native void nativeAudioFocus(int state);
    public static native void nativeStopPlayback();

    private final Handler handler = new Handler(Looper.getMainLooper());
    private AudioManager audio;
    private AudioFocusRequest focus;
    private PowerManager.WakeLock wake;
    private MediaSession session;
    private boolean foreground;
    private int focusAttempts;
    private final Runnable acquireFocus = new Runnable() {
        @Override public void run() {
            if (!foreground || !nativePlaybackWanted()) return;
            int result = audio.requestAudioFocus(focus);
            android.util.Log.i("RustelPlayback", "audio_focus result=" + result + " attempt=" + (++focusAttempts));
            if (result == AudioManager.AUDIOFOCUS_REQUEST_GRANTED) {
                setAudible(true);
            } else if (focusAttempts < 6) {
                // Android updates service/process eligibility asynchronously after
                // startForeground, especially when restarting from the lock screen.
                handler.postDelayed(this, 200);
            } else {
                nativeAudioFocus(-1);
                nativeStopPlayback();
                stopSelf();
            }
        }
    };
    private final Runnable poll = new Runnable() {
        @Override public void run() {
            if (!nativePlaybackWanted()) { stopSelf(); return; }
            handler.postDelayed(this, 250);
        }
    };
    private final BroadcastReceiver noisy = new BroadcastReceiver() {
        @Override public void onReceive(Context context, Intent intent) { stopPlayback(); }
    };

    @Override public void onCreate() {
        super.onCreate();
        audio = getSystemService(AudioManager.class);
        wake = getSystemService(PowerManager.class).newWakeLock(
            PowerManager.PARTIAL_WAKE_LOCK, "rustel:playback");
        wake.setReferenceCounted(false);
        session = new MediaSession(this, "Rustel native playback");
        session.setCallback(new MediaSession.Callback() {
            @Override public void onStop() { stopPlayback(); }
        }, handler);
        getSystemService(NotificationManager.class).createNotificationChannel(
            new NotificationChannel(CHANNEL, "Music playback", NotificationManager.IMPORTANCE_LOW));
        focus = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(new AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build())
            .setWillPauseWhenDucked(true)
            .setOnAudioFocusChangeListener(change -> {
                if (!foreground) return;
                if (change == AudioManager.AUDIOFOCUS_GAIN) setAudible(true);
                else if (change == AudioManager.AUDIOFOCUS_LOSS) stopPlayback();
                else setAudible(false);
            }, handler).build();
        IntentFilter filter = new IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY);
        if (android.os.Build.VERSION.SDK_INT >= 33) registerReceiver(noisy, filter, RECEIVER_NOT_EXPORTED);
        else registerReceiver(noisy, filter);
    }

    private Notification notification(boolean audible) {
        Intent open = new Intent(this, RustelActivity.class)
            .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP | Intent.FLAG_ACTIVITY_SINGLE_TOP);
        PendingIntent content = PendingIntent.getActivity(this, 0, open,
            PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
        PendingIntent stop = PendingIntent.getService(this, 1,
            new Intent(this, PlaybackService.class).setAction(STOP),
            PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
        return new Notification.Builder(this, CHANNEL)
            .setSmallIcon(android.R.drawable.ic_media_play)
            .setContentTitle("Rustel")
            .setContentText(audible ? "Native Studio / DJ playback" : "Waiting for audio focus")
            .setContentIntent(content).setOngoing(true).setOnlyAlertOnce(true)
            .setCategory(Notification.CATEGORY_TRANSPORT).setVisibility(Notification.VISIBILITY_PUBLIC)
            .addAction(new Notification.Action.Builder(android.R.drawable.ic_menu_close_clear_cancel,
                "Stop", stop).build())
            .setStyle(new Notification.MediaStyle().setMediaSession(session.getSessionToken())
                .setShowActionsInCompactView(0)).build();
    }

    private void setAudible(boolean audible) {
        if (audible && !wake.isHeld()) wake.acquire();
        nativeAudioFocus(audible ? 1 : 0);
        if (!audible && wake.isHeld()) wake.release();
        session.setPlaybackState(new PlaybackState.Builder().setActions(PlaybackState.ACTION_STOP)
            .setState(audible ? PlaybackState.STATE_PLAYING : PlaybackState.STATE_PAUSED,
                PlaybackState.PLAYBACK_POSITION_UNKNOWN, audible ? 1 : 0).build());
        if (foreground) getSystemService(NotificationManager.class).notify(NOTIFICATION, notification(audible));
    }

    @Override public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent != null && STOP.equals(intent.getAction())) { stopPlayback(); return START_NOT_STICKY; }
        if (!foreground) {
            // Upgrade before requesting focus: Android 15 requires visible UI or a foreground service.
            startForeground(NOTIFICATION, notification(false), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
            foreground = true;
            running = true;
            session.setActive(true);
            nativeAudioFocus(0);
            focusAttempts = 0;
            handler.post(acquireFocus);
            handler.post(poll);
        }
        return START_NOT_STICKY;
    }

    private void stopPlayback() { nativeAudioFocus(0); nativeStopPlayback(); stopSelf(); }
    @Override public void onDestroy() {
        running = false;
        foreground = false;
        handler.removeCallbacksAndMessages(null);
        nativeAudioFocus(0);
        audio.abandonAudioFocusRequest(focus);
        if (wake.isHeld()) wake.release();
        session.release();
        unregisterReceiver(noisy);
        stopForeground(STOP_FOREGROUND_REMOVE);
        super.onDestroy();
    }
    @Override public IBinder onBind(Intent intent) { return null; }
}
