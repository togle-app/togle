package app.togle.devhost;

import android.Manifest;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.graphics.Typeface;
import android.net.Uri;
import android.os.Bundle;
import android.os.SystemClock;
import android.provider.Settings;
import android.view.Gravity;
import android.view.View;
import android.view.WindowManager;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.TextView;
import androidx.appcompat.app.AppCompatActivity;
import androidx.camera.core.CameraSelector;
import androidx.camera.core.ImageProxy;
import androidx.camera.view.CameraController;
import androidx.camera.view.LifecycleCameraController;
import androidx.camera.view.PreviewView;
import androidx.core.view.ViewCompat;
import androidx.core.view.WindowInsetsCompat;
import java.nio.ByteBuffer;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/** Permission and camera surface only. The invitation never leaves Rust. */
public final class PairingScannerActivity extends AppCompatActivity {
    private static final int PERMISSION = 51;
    private static final int PASTE = RESULT_FIRST_USER;
    private static native int analyze(long ticket, ByteBuffer pixels, int width, int height, int stride);

    private final ExecutorService analyzer = Executors.newSingleThreadExecutor();
    private long ticket;
    private long lastFrame;
    private boolean asked;
    private volatile boolean visible;
    private LifecycleCameraController camera;
    private TextView message;
    private Button permission;
    private PreviewView preview;
    private int primary;
    private int accent;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        ticket = getIntent().getLongExtra("ticket", 0);
        // A restored Activity no longer owns the Rust request or its native library.
        if (ticket == 0 || state != null) {
            finish();
            return;
        }
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        boolean dark = (getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK)
                == Configuration.UI_MODE_NIGHT_YES;
        primary = dark ? 0xfff4f4f6 : 0xff222334;
        accent = dark ? 0xffb8abff : 0xff6547cb;
        LinearLayout page = new LinearLayout(this);
        page.setOrientation(LinearLayout.VERTICAL);
        page.setBackgroundColor(dark ? 0xff1b1c26 : 0xfffafafc);
        int margin = (int) (16 * getResources().getDisplayMetrics().density);
        page.setPadding(margin, margin, margin, margin);
        ViewCompat.setOnApplyWindowInsetsListener(page, (v, insets) -> {
            androidx.core.graphics.Insets bars = insets.getInsets(
                    WindowInsetsCompat.Type.systemBars() | WindowInsetsCompat.Type.displayCutout());
            v.setPadding(margin + bars.left, margin + bars.top, margin + bars.right, margin + bars.bottom);
            return insets;
        });
        LinearLayout header = new LinearLayout(this);
        header.setGravity(Gravity.CENTER_VERTICAL);
        TextView title = label("Scan pairing QR code");
        title.setTypeface(Typeface.DEFAULT_BOLD);
        title.setTextSize(20);
        title.setAccessibilityHeading(true);
        header.addView(title, new LinearLayout.LayoutParams(0, -2, 1));
        header.addView(button("Cancel", v -> finish()));
        page.addView(header);
        message = label("Opening camera…");
        message.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        page.addView(message);
        permission = button("Allow camera", v -> ask());
        permission.setVisibility(View.GONE);
        page.addView(permission);
        preview = new PreviewView(this);
        preview.setImplementationMode(PreviewView.ImplementationMode.COMPATIBLE);
        page.addView(preview, new LinearLayout.LayoutParams(-1, 0, 1));
        page.addView(button("Paste invitation", v -> {
            setResult(PASTE);
            finish();
        }));
        setContentView(page);
        if (!allowed()) ask();
    }

    private TextView label(String text) {
        TextView view = new TextView(this);
        view.setText(text);
        view.setTextColor(primary);
        view.setTextSize(15);
        view.setPadding(0, 12, 0, 20);
        return view;
    }

    private Button button(String title, View.OnClickListener listener) {
        Button button = new Button(this, null, android.R.attr.borderlessButtonStyle);
        button.setText(title);
        button.setAllCaps(false);
        button.setTextColor(accent);
        button.setOnClickListener(listener);
        return button;
    }

    private boolean allowed() {
        return checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED;
    }

    private void ask() {
        asked = true;
        requestPermissions(new String[]{Manifest.permission.CAMERA}, PERMISSION);
    }

    @Override
    public void onRequestPermissionsResult(int request, String[] permissions, int[] results) {
        super.onRequestPermissionsResult(request, permissions, results);
        if (request == PERMISSION && visible) refresh();
    }

    @Override
    protected void onResume() {
        super.onResume();
        visible = true;
        if (!isFinishing()) refresh();
    }

    private void refresh() {
        if (!allowed()) {
            stopCamera();
            message.setText("Allow camera access to scan an invitation.");
            preview.setVisibility(View.INVISIBLE);
            permission.setVisibility(View.VISIBLE);
            if (asked && !shouldShowRequestPermissionRationale(Manifest.permission.CAMERA)) {
                permission.setText("Open settings");
                permission.setOnClickListener(v -> {
                    try {
                        startActivity(new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                                Uri.fromParts("package", getPackageName(), null)));
                    } catch (RuntimeException error) {
                        unavailable();
                    }
                });
            } else {
                permission.setText("Allow camera");
                permission.setOnClickListener(v -> ask());
            }
            return;
        }
        permission.setVisibility(View.GONE);
        if (camera != null) return;
        preview.setVisibility(View.VISIBLE);
        message.setText("Point the camera at the invitation shown in Togle.");
        try {
            LifecycleCameraController current = new LifecycleCameraController(this);
            camera = current;
            current.setEnabledUseCases(CameraController.IMAGE_ANALYSIS);
            current.getInitializationFuture().addListener(() -> {
                if (camera != current || !visible || isFinishing()) return;
                try {
                    current.getInitializationFuture().get();
                    CameraSelector selector = current.hasCamera(CameraSelector.DEFAULT_BACK_CAMERA)
                            ? CameraSelector.DEFAULT_BACK_CAMERA : CameraSelector.DEFAULT_FRONT_CAMERA;
                    if (!current.hasCamera(selector)) {
                        unavailable();
                        return;
                    }
                    current.setCameraSelector(selector);
                    current.setImageAnalysisAnalyzer(analyzer, image -> readFrame(current, image));
                    preview.setController(current);
                    current.bindToLifecycle(this);
                } catch (Exception error) {
                    unavailable();
                }
            }, getMainExecutor());
        } catch (RuntimeException error) {
            unavailable();
        }
    }

    private void readFrame(LifecycleCameraController owner, ImageProxy image) {
        int result;
        try {
            long time = SystemClock.elapsedRealtime();
            if (!visible || time - lastFrame < 180) return;
            lastFrame = time;
            ImageProxy.PlaneProxy y = image.getPlanes()[0];
            result = y.getPixelStride() == 1
                    ? analyze(ticket, y.getBuffer().slice(), image.getWidth(), image.getHeight(), y.getRowStride())
                    : -1;
        } catch (RuntimeException | UnsatisfiedLinkError error) {
            result = -1;
        } finally {
            image.close();
        }
        if (result == 0) return;
        int outcome = result;
        runOnUiThread(() -> {
            if (!visible || camera != owner || isFinishing()) return;
            if (outcome == 2) {
                setResult(RESULT_OK);
                finish();
            } else if (outcome == 1) {
                message.setText("Scan the pairing invitation shown in Togle.");
            } else {
                unavailable();
            }
        });
    }

    private void unavailable() {
        stopCamera();
        preview.setVisibility(View.INVISIBLE);
        message.setText("The camera is unavailable. Paste the invitation to continue.");
    }

    private void stopCamera() {
        LifecycleCameraController current = camera;
        camera = null;
        if (current != null) {
            current.clearImageAnalysisAnalyzer();
            current.unbind();
            preview.setController(null);
        }
    }

    @Override
    protected void onPause() {
        visible = false;
        stopCamera();
        super.onPause();
    }

    @Override
    protected void onDestroy() {
        analyzer.shutdown();
        super.onDestroy();
    }
}
