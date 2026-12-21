package app.togle.devhost;

import com.google.androidgamesdk.GameActivity;
import com.google.androidgamesdk.gametextinput.State;

public final class TogleActivity extends GameActivity {
    private static native void updateIme(String text, int composingStart, int composingEnd);

    @Override
    public void stateChanged(State state, boolean dismissed) {
        super.stateChanged(state, dismissed);
        if (state != null && state.text != null) {
            updateIme(state.text, state.composingRegionStart, state.composingRegionEnd);
        }
    }
}
