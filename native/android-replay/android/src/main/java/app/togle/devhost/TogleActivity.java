package app.togle.devhost;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.os.Build;
import android.os.PersistableBundle;
import com.google.androidgamesdk.GameActivity;
import com.google.androidgamesdk.gametextinput.State;

public final class TogleActivity extends GameActivity {
    private static native void updateIme(String text, int composingStart, int composingEnd);
    private static native void setForeground(boolean active);

    @Override
    protected void onPause() {
        setForeground(false);
        super.onPause();
    }

    @Override
    protected void onResume() {
        super.onResume();
        setForeground(true);
    }

    public boolean copyTerminalText(String text) {
        ClipboardManager clipboard = getSystemService(ClipboardManager.class);
        if (clipboard == null) {
            return false;
        }
        ClipData clip = ClipData.newPlainText("Terminal", text);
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

    @Override
    public void stateChanged(State state, boolean dismissed) {
        super.stateChanged(state, dismissed);
        if (state != null && state.text != null) {
            updateIme(state.text, state.composingRegionStart, state.composingRegionEnd);
        }
    }
}
