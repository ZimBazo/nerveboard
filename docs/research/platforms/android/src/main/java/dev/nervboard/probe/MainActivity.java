package dev.nervboard.probe;

import android.graphics.Color;
import android.os.Build;
import android.text.InputType;
import android.view.KeyEvent;
import android.view.Window;
import android.view.WindowManager;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import androidx.core.view.WindowCompat;
import com.google.androidgamesdk.GameActivity;

public final class MainActivity extends GameActivity {
    static {
        System.loadLibrary("nervboard_android_probe");
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        // AOSP LatinIME посылает цифры через sendKeyEvent. В GameTextInput
        // 4.4.0 этот путь включает остаток документа в композицию IME и
        // добавляет лишний шаг Undo. Передаём символ через обычный commitText.
        if (mSurfaceView == null || (event.getFlags() & KeyEvent.FLAG_SOFT_KEYBOARD) == 0
                || !event.isPrintingKey() || event.isCtrlPressed() || event.isMetaPressed()) {
            return super.dispatchKeyEvent(event);
        }
        int codePoint = event.getUnicodeChar();
        InputConnection input = mSurfaceView.onCreateInputConnection(new EditorInfo());
        if (input == null || !Character.isValidCodePoint(codePoint) || Character.isISOControl(codePoint)) {
            return super.dispatchKeyEvent(event);
        }
        if (event.getAction() == KeyEvent.ACTION_UP) return true;
        if (event.getAction() != KeyEvent.ACTION_DOWN) return super.dispatchKeyEvent(event);
        return input.commitText(new String(Character.toChars(codePoint)), 1);
    }

    @Override
    public void setImeEditorInfoFields(int inputType, int actionId, int imeOptions) {
        // gpdoc оставляет действие Enter неопределённым. В таком поле
        // GameTextInput отфильтрует переводы строк уже при получении фокуса.
        if ((inputType & InputType.TYPE_MASK_CLASS) == InputType.TYPE_CLASS_TEXT
                && actionId == EditorInfo.IME_ACTION_UNSPECIFIED) {
            inputType |= InputType.TYPE_TEXT_FLAG_MULTI_LINE;
            actionId = EditorInfo.IME_ACTION_NONE;
            imeOptions = (imeOptions & ~EditorInfo.IME_MASK_ACTION) | actionId;
        }
        super.setImeEditorInfoFields(inputType, actionId, imeOptions);
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onSetUpWindow() {
        super.onSetUpWindow();
        // GPUI применяет insets сам. Поверхность занимает всё окно.
        Window window = getWindow();
        WindowCompat.setDecorFitsSystemWindows(window, false);
        window.setStatusBarColor(Color.TRANSPARENT);
        window.setNavigationBarColor(Color.TRANSPARENT);
        if (Build.VERSION.SDK_INT >= 29) {
            window.setNavigationBarContrastEnforced(false);
        }
        WindowManager.LayoutParams params = window.getAttributes();
        params.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
        window.setAttributes(params);
        WindowCompat.getInsetsController(window, window.getDecorView()).setAppearanceLightStatusBars(true);
        WindowCompat.getInsetsController(window, window.getDecorView()).setAppearanceLightNavigationBars(true);
    }
}
