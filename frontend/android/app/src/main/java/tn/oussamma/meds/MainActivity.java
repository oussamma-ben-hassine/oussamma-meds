package tn.oussamma.meds;

import android.os.Bundle;
import com.getcapacitor.BridgeActivity;

public class MainActivity extends BridgeActivity {
    @Override
    public void onCreate(Bundle savedInstanceState) {
        registerPlugin(MedsPushPlugin.class);
        super.onCreate(savedInstanceState);
    }
}
