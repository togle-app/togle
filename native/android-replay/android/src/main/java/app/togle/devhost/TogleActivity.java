package app.togle.devhost;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Intent;
import android.content.res.Configuration;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.PersistableBundle;
import android.provider.OpenableColumns;
import android.provider.Settings;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.View;
import android.view.WindowManager;
import androidx.activity.OnBackPressedCallback;
import androidx.core.view.ViewCompat;
import androidx.core.view.WindowInsetsCompat;
import androidx.core.view.WindowInsetsControllerCompat;
import com.google.androidgamesdk.GameActivity;
import com.google.androidgamesdk.gametextinput.State;
import java.io.ByteArrayOutputStream;
import java.io.FileDescriptor;
import java.io.InputStream;
import java.io.PrintWriter;

public final class TogleActivity extends GameActivity {
    private static native void updateIme(String text, int composingStart, int composingEnd);
    private static native void setForeground(boolean active);
    private static native void updateAppearance(boolean dark, boolean reducedMotion);
    private static native String reloadStatus(boolean prepare);
    private static native void pickedChatImage(long ticket, String name, byte[] bytes, boolean failed);
    private static native void scannerClosed(long ticket, int result);
    private static native boolean backPressed();
    private static native void networkChanged(boolean online);
    private static final int SCAN_INVITATION = 415;
    private long scannerTicket;
    private static final int PICK_CHAT_IMAGE = 414;
    private static final int MAX_CHAT_IMAGE_BYTES = 8 * 1024 * 1024;
    private long imageTicket;
    private volatile int navigationInsetBottom;
    private volatile boolean keyboardOpen;
    private volatile boolean terminalKeys;
    private int look;
    private ConnectivityManager.NetworkCallback network;

    public String pairingDeviceName() {
        try {
            String name = Settings.Global.getString(getContentResolver(), Settings.Global.DEVICE_NAME);
            if (name != null && !name.trim().isEmpty()) return name;
        } catch (SecurityException ignored) {
            // Some systems keep the chosen name private.
        }
        return Build.MODEL;
    }

    // Android reports Back as a key, or through this callback once an app
    // targets Android 16. It never does both for one press.
    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        getOnBackPressedDispatcher().addCallback(this, new OnBackPressedCallback(true) {
            @Override
            public void handleOnBackPressed() {
                goBack();
            }
        });
        watchNetwork();
    }

    @Override
    protected void onDestroy() {
        if (network != null) {
            getSystemService(ConnectivityManager.class).unregisterNetworkCallback(network);
            network = null;
        }
        super.onDestroy();
    }

    // Without this permission the app works as if there always was a network.
    private void watchNetwork() {
        ConnectivityManager manager = getSystemService(ConnectivityManager.class);
        ConnectivityManager.NetworkCallback callback = new ConnectivityManager.NetworkCallback() {
            @Override
            public void onAvailable(Network it) {
                networkChanged(true);
            }

            @Override
            public void onLost(Network it) {
                networkChanged(false);
            }
        };
        try {
            manager.registerDefaultNetworkCallback(callback);
            network = callback;
            networkChanged(manager.getActiveNetwork() != null);
        } catch (RuntimeException unavailable) {
            android.util.Log.w("TogleNative", "The state of the network is unavailable");
        }
    }

    public void openNetwork() {
        runOnUiThread(() -> {
            String settings = Build.VERSION.SDK_INT >= 29
                    ? Settings.Panel.ACTION_INTERNET_CONNECTIVITY
                    : Settings.ACTION_WIRELESS_SETTINGS;
            try {
                startActivity(new Intent(settings));
            } catch (RuntimeException unavailable) {
                android.util.Log.w("TogleNative", "The network settings are unavailable");
            }
        });
    }

    private void goBack() {
        if (!backPressed()) moveTaskToBack(true);
    }

    public void leaveApp() {
        runOnUiThread(() -> moveTaskToBack(true));
    }

    // Called on entering or leaving a terminal. LDPlayer's combined keyboard
    // and touch device stops delivering PC keys while an invisible IME is up.
    // Its input device is stable even when the emulated phone model changes.
    public boolean routeTerminalKeys(boolean active) {
        terminalKeys = active;
        if (active) {
            for (int id : InputDevice.getDeviceIds()) {
                InputDevice device = InputDevice.getDevice(id);
                if (device != null && device.getVendorId() == 0xdbdb
                        && device.getProductId() == 1
                        && device.supportsSource(InputDevice.SOURCE_KEYBOARD)
                        && device.getKeyboardType() == InputDevice.KEYBOARD_TYPE_ALPHABETIC) {
                    return true;
                }
            }
        }
        return false;
    }

    // The game text editor can consume physical keys and turn them into
    // edits of its own buffer. Give terminal keys to the native window once.
    // Keep system buttons, soft keyboard composition and other editors intact.
    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        int code = event.getKeyCode();
        if (code == KeyEvent.KEYCODE_BACK) {
            if (event.getAction() == KeyEvent.ACTION_UP && !event.isCanceled()) goBack();
            return true;
        }
        boolean hardware = terminalKeys && event.isFromSource(InputDevice.SOURCE_KEYBOARD)
                && (event.getFlags() & KeyEvent.FLAG_SOFT_KEYBOARD) == 0
                && !event.isSystem() && !event.isMetaPressed();
        if (hardware || code == KeyEvent.KEYCODE_DPAD_LEFT || code == KeyEvent.KEYCODE_DPAD_RIGHT
                || code == KeyEvent.KEYCODE_DPAD_UP || code == KeyEvent.KEYCODE_DPAD_DOWN) {
            if (event.getAction() == KeyEvent.ACTION_DOWN) {
                return super.onKeyDown(code, event);
            }
            if (event.getAction() == KeyEvent.ACTION_UP) {
                return super.onKeyUp(code, event);
            }
        }
        return super.dispatchKeyEvent(event);
    }

    @Override
    public void dump(String prefix, FileDescriptor fd, PrintWriter writer, String[] args) {
        // Local Dev watcher flags only. No draft, identity or screen content.
        boolean devPackage = "app.togle.native.dev".equals(getPackageName())
                || "app.togle.native.dev.fixture".equals(getPackageName());
        if (devPackage && args != null
                && args.length == 1
                && ("togle-reload".equals(args[0]) || "togle-prepare-reload".equals(args[0]))) {
            String issue = reloadStatus("togle-prepare-reload".equals(args[0]));
            boolean ready = "ready".equals(issue);
            writer.println(prefix + "TogleDevReload=" + (ready ? "ready" : "busy"));
            if (!ready && issue != null) writer.println(prefix + "TogleDevIssue=" + issue);
            writer.println(prefix + "TogleDevPrepare=1");
            writer.println(prefix + "TogleDevForeground=" + (hasWindowFocus() ? "1" : "0"));
            return;
        }
        super.dump(prefix, fd, writer, args);
    }

    @Override
    public WindowInsetsCompat onApplyWindowInsets(View view, WindowInsetsCompat insets) {
        WindowInsetsCompat result = super.onApplyWindowInsets(view, insets);
        updateNavigationInset(insets);
        return result;
    }

    @Override
    public void onGlobalLayout() {
        super.onGlobalLayout();
        if (mSurfaceView != null) {
            updateNavigationInset(ViewCompat.getRootWindowInsets(mSurfaceView));
        }
    }

    private void updateNavigationInset(WindowInsetsCompat insets) {
        View surface = mSurfaceView;
        if (insets == null || surface == null || !surface.isLaidOut()) {
            return;
        }
        View decor = getWindow().getDecorView();
        int[] position = new int[2];
        decor.getLocationInWindow(position);
        int decorBottom = position[1] + decor.getHeight();
        surface.getLocationInWindow(position);
        int surfaceBottom = position[1] + surface.getHeight();
        int excluded = Math.max(0, decorBottom - surfaceBottom);
        int system = insets.getInsets(WindowInsetsCompat.Type.navigationBars()
                | WindowInsetsCompat.Type.displayCutout()).bottom;
        navigationInsetBottom = Math.max(0, system - excluded);
        // A keyboard without keys on the screen covers nothing.
        int keys = insets.getInsets(WindowInsetsCompat.Type.ime()).bottom - system;
        keyboardOpen = keys > 80 * getResources().getDisplayMetrics().density;
    }

    public boolean keyboardOpen() {
        return keyboardOpen;
    }

    public int navigationInsetBottom() {
        return navigationInsetBottom;
    }

    @Override
    protected void onPause() {
        setForeground(false);
        super.onPause();
    }

    @Override
    protected void onResume() {
        super.onResume();
        applyAppearance(getResources().getConfiguration());
        setForeground(true);
    }

    @Override
    public void onConfigurationChanged(Configuration configuration) {
        super.onConfigurationChanged(configuration);
        applyAppearance(configuration);
    }

    // The look that someone chose in the settings: 0 follows the phone, 1 is
    // light and 2 is dark. "hidden" keeps Togle out of screenshots.
    public void applyChoice(int look, boolean hidden) {
        runOnUiThread(() -> {
            this.look = look;
            if (hidden) {
                getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
            } else {
                getWindow().clearFlags(WindowManager.LayoutParams.FLAG_SECURE);
            }
            applyAppearance(getResources().getConfiguration());
        });
    }

    private void applyAppearance(Configuration configuration) {
        boolean dark = look == 0 ? isDark(configuration) : look == 2;
        updateAppearance(dark, !android.animation.ValueAnimator.areAnimatorsEnabled());
        // The page goes on behind the clock, so that needs the other color.
        new WindowInsetsControllerCompat(getWindow(), getWindow().getDecorView())
                .setAppearanceLightStatusBars(!dark);
    }

    private static boolean isDark(Configuration configuration) {
        return (configuration.uiMode & Configuration.UI_MODE_NIGHT_MASK)
                == Configuration.UI_MODE_NIGHT_YES;
    }

    public boolean copyTerminalText(String text) {
        ClipboardManager clipboard = getSystemService(ClipboardManager.class);
        if (clipboard == null) {
            return false;
        }
        ClipData clip = ClipData.newPlainText("Togle", text);
        if (Build.VERSION.SDK_INT >= 24) {
            PersistableBundle extras = new PersistableBundle();
            extras.putBoolean("android.content.extra.IS_SENSITIVE", true);
            clip.getDescription().setExtras(extras);
        }
        clipboard.setPrimaryClip(clip);
        return true;
    }

    public String pasteTerminalText() {
        ClipboardManager clipboard = getSystemService(ClipboardManager.class);
        ClipData clip = clipboard == null ? null : clipboard.getPrimaryClip();
        if (clip == null || clip.getItemCount() == 0) {
            return null;
        }
        CharSequence text = clip.getItemAt(0).getText();
        return text == null ? null : text.toString();
    }

    public void shareText(String text) {
        Intent send = new Intent(Intent.ACTION_SEND);
        send.setType("text/plain");
        send.putExtra(Intent.EXTRA_TEXT, text);
        runOnUiThread(() -> {
            try {
                startActivity(Intent.createChooser(send, null));
            } catch (RuntimeException unavailable) {
                android.util.Log.w("TogleNative", "The share sheet is unavailable");
            }
        });
    }

    public void scanInvitation(long ticket) {
        runOnUiThread(() -> {
            if (scannerTicket != 0) {
                scannerClosed(ticket, 2);
                return;
            }
            scannerTicket = ticket;
            try {
                Intent scan = new Intent().setClassName(this, "app.togle.devhost.PairingScannerActivity");
                scan.putExtra("ticket", ticket);
                startActivityForResult(scan, SCAN_INVITATION);
            } catch (RuntimeException unavailable) {
                scannerTicket = 0;
                scannerClosed(ticket, 2);
            }
        });
    }

    public void chooseChatImage(long ticket) {
        runOnUiThread(() -> {
            if (imageTicket != 0) {
                pickedChatImage(ticket, null, null, true);
                return;
            }
            imageTicket = ticket;
            Intent choose = new Intent(Intent.ACTION_OPEN_DOCUMENT);
            choose.addCategory(Intent.CATEGORY_OPENABLE);
            choose.setType("image/*");
            choose.putExtra(Intent.EXTRA_MIME_TYPES, new String[] {"image/png", "image/jpeg"});
            try {
                startActivityForResult(choose, PICK_CHAT_IMAGE);
            } catch (RuntimeException unavailable) {
                imageTicket = 0;
                pickedChatImage(ticket, null, null, true);
            }
        });
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode == SCAN_INVITATION && scannerTicket != 0) {
            long ticket = scannerTicket;
            scannerTicket = 0;
            scannerClosed(ticket, resultCode);
            return;
        }
        if (requestCode != PICK_CHAT_IMAGE || imageTicket == 0) {
            return;
        }
        long ticket = imageTicket;
        imageTicket = 0;
        Uri source = data == null ? null : data.getData();
        if (resultCode != RESULT_OK || source == null) {
            pickedChatImage(ticket, null, null, false);
            return;
        }
        if (!"content".equals(source.getScheme())) {
            pickedChatImage(ticket, null, null, true);
            return;
        }
        new Thread(() -> readChatImage(ticket, source), "togle-chat-image-picker").start();
    }

    private void readChatImage(long ticket, Uri source) {
        try (InputStream input = getContentResolver().openInputStream(source)) {
            if (input == null) {
                pickedChatImage(ticket, null, null, true);
                return;
            }
            String name = null;
            try (android.database.Cursor cursor = getContentResolver().query(source,
                    new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
                if (cursor != null && cursor.moveToFirst()) {
                    name = cursor.getString(0);
                }
            } catch (RuntimeException ignored) {
                // The picker can provide valid image bytes without a display name.
            }
            ByteArrayOutputStream result = new ByteArrayOutputStream();
            byte[] block = new byte[48 * 1024];
            for (int length; (length = input.read(block)) != -1;) {
                if (result.size() + length > MAX_CHAT_IMAGE_BYTES) {
                    pickedChatImage(ticket, null, null, true);
                    return;
                }
                result.write(block, 0, length);
            }
            pickedChatImage(ticket, name, result.toByteArray(), false);
        } catch (java.io.IOException | RuntimeException unavailable) {
            pickedChatImage(ticket, null, null, true);
        }
    }

    @Override
    public void stateChanged(State state, boolean dismissed) {
        super.stateChanged(state, dismissed);
        if (state != null && state.text != null) {
            updateIme(state.text, state.composingRegionStart, state.composingRegionEnd);
        }
    }
}
