package app.togle.devhost;

import android.content.Context;
import android.util.Base64;
import androidx.datastore.preferences.PreferencesProto.PreferenceMap;
import androidx.datastore.preferences.PreferencesProto.Value;
import androidx.datastore.preferences.protobuf.CodedInputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.security.Key;
import java.security.KeyStore;
import java.util.Arrays;
import java.util.Map;
import javax.crypto.Cipher;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

/** Reads supported Expo Beta records without creating keys or rewriting the store. */
public final class ExpoPairing {
    private static final String PREFIX = "app.togle.mobile.v1:account:";
    private static final String CIPHER = "KeystoreAESGCM_NoAuth";
    private static final int IV_LENGTH = 12;
    private static final int TAG_LENGTH = 16;
    private static final int STORE_LIMIT = 4 * 1024 * 1024;
    private static final byte[] USERNAME = "Togle".getBytes(StandardCharsets.UTF_8);

    private ExpoPairing() {}

    // The caller must validate the build's package, release realm and freshly signed-in user.
    public static byte[][] read(Context context, String user) throws Exception {
        String account = accountPrefix(user);
        Map<String, Value> records = readStore(context);
        if (records.isEmpty()) return null;
        KeyStore keys = keyStore();
        byte[] identity = readRecord(records, keys, account + "reach-identity", 1024);
        byte[] book = null;
        try {
            book = readRecord(records, keys, account + "reach-book", 256 * 1024);
            if (identity == null && book == null) {
                return null;
            }
            if (identity == null || book == null) {
                throw new IOException("The saved pairing is incomplete");
            }
            return new byte[][] {identity, book};
        } catch (Exception error) {
            if (identity != null) Arrays.fill(identity, (byte) 0);
            if (book != null) Arrays.fill(book, (byte) 0);
            throw error;
        }
    }

    public static byte[] readPersonalTasks(Context context, String user) throws Exception {
        String service = accountPrefix(user) + "personal-todos-v1";
        Map<String, Value> records = readStore(context);
        if (records.isEmpty()) return null;
        return readRecord(records, keyStore(), service, 256 * 1024);
    }

    private static String accountPrefix(String user) throws IOException {
        if (!user.matches("[A-Za-z0-9_-]{1,128}")) {
            throw new IOException("Invalid legacy device account");
        }
        return PREFIX + user + ':';
    }

    private static Map<String, Value> readStore(Context context) throws IOException {
        File store = new File(context.getFilesDir(), "datastore/RN_KEYCHAIN.preferences_pb");
        if (!store.exists()) return java.util.Collections.emptyMap();
        try (FileInputStream stream = new FileInputStream(store)) {
            CodedInputStream input = CodedInputStream.newInstance(stream);
            input.setSizeLimit(STORE_LIMIT);
            return PreferenceMap.parseFrom(input).getPreferencesMap();
        }
    }

    private static KeyStore keyStore() throws Exception {
        KeyStore keys = KeyStore.getInstance("AndroidKeyStore");
        keys.load(null);
        return keys;
    }

    private static byte[] readRecord(
        Map<String, Value> records, KeyStore keys, String service, int limit
    ) throws GeneralSecurityException, IOException {
        Value cipher = records.get(service + ":c");
        Value username = records.get(service + ":u");
        Value password = records.get(service + ":p");
        if (cipher == null && username == null && password == null) {
            return null;
        }
        if (cipher == null || !cipher.hasString() || !CIPHER.equals(cipher.getString())
            || username == null || !username.hasString() || password == null || !password.hasString()
            || records.containsKey(service + ":a")) {
            throw new IOException("Unsupported legacy pairing credential");
        }
        Key savedKey = keys.getKey(service, null);
        if (!(savedKey instanceof SecretKey)) {
            throw new GeneralSecurityException("The legacy pairing key is unavailable");
        }
        SecretKey key = (SecretKey) savedKey;
        byte[] plaintext = open(key, username.getString(), USERNAME.length);
        try {
            if (!Arrays.equals(plaintext, USERNAME)) {
                throw new GeneralSecurityException("Invalid legacy pairing credential");
            }
        } finally {
            Arrays.fill(plaintext, (byte) 0);
        }
        return open(key, password.getString(), limit);
    }

    private static byte[] open(SecretKey key, String data, int limit)
        throws GeneralSecurityException, IOException {
        if (data.length() > (limit + IV_LENGTH + TAG_LENGTH) * 2 + 16) {
            throw new IOException("The legacy pairing record is too large");
        }
        byte[] bytes = Base64.decode(data, Base64.DEFAULT);
        if (bytes.length < IV_LENGTH + TAG_LENGTH || bytes.length > limit + IV_LENGTH + TAG_LENGTH) {
            throw new IOException("Invalid legacy pairing record");
        }
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.DECRYPT_MODE, key, new GCMParameterSpec(TAG_LENGTH * 8, bytes, 0, IV_LENGTH));
        return cipher.doFinal(bytes, IV_LENGTH, bytes.length - IV_LENGTH);
    }
}
