package app.togle.devhost;
import android.app.Activity;
import android.os.Bundle;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.util.Base64;
import android.util.Log;
import androidx.datastore.preferences.PreferencesProto.PreferenceMap;
import androidx.datastore.preferences.PreferencesProto.Value;
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.Arrays;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import org.json.JSONObject;

public class PairingFixture extends Activity {
    private String logTag() {
        String packageName = getPackageName();
        return "TogleExpo" + packageName.substring(packageName.length() - 8);
    }
    public void onCreate(Bundle state) {
        super.onCreate(state);
        try {
            byte[] json = bytes(getAssets().open("pairing.json"));
            JSONObject fixture = new JSONObject(new String(json, StandardCharsets.UTF_8));
            String user = fixture.getString("account");
            String[] records = {"reach-identity", "reach-book"};
            byte[][] plaintext = {
                fixture.getJSONObject("identity").toString().getBytes(StandardCharsets.UTF_8),
                fixture.getJSONObject("membership").toString().getBytes(StandardCharsets.UTF_8)
            };
            File store = new File(getFilesDir(), "datastore/RN_KEYCHAIN.preferences_pb");
            if (getIntent().getBooleanExtra("write", false)) {
                PreferenceMap.Builder builder = PreferenceMap.newBuilder();
                for (int i = 0; i < records.length; i++) {
                    writeRecord(builder, user, records[i], plaintext[i]);
                }
                String authAlias = writeRecord(builder, "auth-bound", records[0], plaintext[0]);
                builder.putPreferences(authAlias + ":a", Value.newBuilder().setInteger(15).build());
                store.getParentFile().mkdirs();
                byte[] encoded = builder.build().toByteArray();
                try (FileOutputStream stream = new FileOutputStream(store)) {
                    stream.write(encoded);
                }
                getPreferences(0).edit().putString("before", digest(encoded)).commit();
                Log.i(logTag(), "Expo-format DataStore written");
            } else {
                if (ExpoPairing.read(this, "different-user") != null) throw new Exception("Wrong account was read");
                try {
                    ExpoPairing.read(this, "auth-bound");
                    throw new IllegalStateException("Auth-bound credential was read");
                } catch (IOException expected) {
                    if (!expected.getMessage().contains("Unsupported")) throw expected;
                }
                byte[][] converted = ExpoPairing.read(this, user);
                for (int i = 0; i < records.length; i++) {
                    if (!Arrays.equals(plaintext[i], converted[i])) throw new Exception("Data changed");
                    Arrays.fill(converted[i], (byte) 0);
                }
                if (!getPreferences(0).getString("before", "").equals(digest(bytes(new FileInputStream(store))))) {
                    throw new Exception("Legacy store was rewritten");
                }
                Log.i(logTag(), "Signed replacement reopened the original KeyStore pairing and preserved ciphertext");
            }
        } catch (Exception error) {
            Log.e(logTag(), "Fixture failed: " + error.getClass().getSimpleName() + ": " + error.getMessage());
        }
        finish();
    }

    private static byte[] bytes(InputStream stream) throws Exception {
        try (InputStream input = stream; ByteArrayOutputStream output = new ByteArrayOutputStream()) {
            byte[] chunk = new byte[4096];
            for (int n; (n = input.read(chunk)) >= 0;) output.write(chunk, 0, n);
            return output.toByteArray();
        }
    }

    private static String digest(byte[] bytes) throws Exception {
        return Base64.encodeToString(MessageDigest.getInstance("SHA-256").digest(bytes), Base64.NO_WRAP);
    }

    private static String writeRecord(PreferenceMap.Builder builder, String user, String record, byte[] plaintext)
        throws Exception {
        String service = "app.togle.mobile.v1:account:" + user + ":" + record;
        KeyGenerator generator = KeyGenerator.getInstance("AES", "AndroidKeyStore");
        generator.init(new KeyGenParameterSpec.Builder(service,
                KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
            .setKeySize(256).setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).build());
        SecretKey key = generator.generateKey();
        builder.putPreferences(service + ":c", Value.newBuilder().setString("KeystoreAESGCM_NoAuth").build());
        builder.putPreferences(service + ":u", Value.newBuilder().setString(
            encrypt(key, "Togle".getBytes(StandardCharsets.UTF_8))).build());
        builder.putPreferences(service + ":p", Value.newBuilder().setString(encrypt(key, plaintext)).build());
        return service;
    }

    private static String encrypt(SecretKey key, byte[] plaintext) throws Exception {
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.ENCRYPT_MODE, key);
        try (ByteArrayOutputStream output = new ByteArrayOutputStream()) {
            output.write(cipher.getIV());
            output.write(cipher.doFinal(plaintext));
            return Base64.encodeToString(output.toByteArray(), Base64.DEFAULT);
        }
    }
}