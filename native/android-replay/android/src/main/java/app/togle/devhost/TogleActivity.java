package app.togle.devhost;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.os.PersistableBundle;
import android.provider.OpenableColumns;
import com.google.androidgamesdk.GameActivity;
import com.google.androidgamesdk.gametextinput.State;
import java.io.ByteArrayOutputStream;
import java.io.InputStream;

public final class TogleActivity extends GameActivity {
    private static native void updateIme(String text, int composingStart, int composingEnd);
    private static native void setForeground(boolean active);
    private static native void pickedChatImage(long ticket, String name, byte[] bytes, boolean failed);
    private static final int PICK_CHAT_IMAGE = 414;
    private static final int MAX_CHAT_IMAGE_BYTES = 8 * 1024 * 1024;
    private long imageTicket;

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
