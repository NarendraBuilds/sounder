package app.sounder.deck.ui

import android.Manifest
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.sounder.deck.ui.components.Haptics
import app.sounder.deck.ui.components.Messages
import app.sounder.deck.ui.deck.DeckScreen
import app.sounder.deck.ui.scanner.ScannerScreen
import app.sounder.deck.ui.servers.ServersScreen
import kotlinx.coroutines.launch

/** Root composable: picks the screen, shows one-shot messages and handles the local network permission. */
@Composable
fun DeckApp(vm: DeckViewModel) {
    val screen by vm.screen.collectAsStateWithLifecycle()
    val snackbar = remember { SnackbarHostState() }
    val context = LocalContext.current
    val view = LocalView.current

    LaunchedEffect(vm) {
        vm.messages.collect { m ->
            if (m is UiMessage.RateLimited) Haptics(view, enabled = true).reject()
            snackbar.currentSnackbarData?.dismiss()
            launch { snackbar.showSnackbar(Messages.text(context, m), duration = SnackbarDuration.Short) }
        }
    }

    val lan = rememberLocalNetworkPermission(onResult = vm::setLocalNetworkGranted)

    when (screen) {
        Screen.Servers -> ServersScreen(
            vm = vm,
            snackbar = snackbar,
            localNetworkDenied = !lan.granted,
            onGrantLocalNetwork = lan.request,
        )
        Screen.Scanner -> ScannerScreen(snackbar = snackbar, onScanned = vm::onQrScanned, onClose = vm::closeScanner)
        Screen.Deck -> DeckScreen(vm, snackbar)
    }
}

/** State of the Android 17 `ACCESS_LOCAL_NETWORK` permission (always granted on older releases). */
class LocalNetworkPermission(val granted: Boolean, val request: () -> Unit)

/**
 * Asks for `ACCESS_LOCAL_NETWORK` once on SDK 37+, re-checks on every resume (it can be granted in system settings)
 * and reports changes through [onResult]. A second "Allow" after a permanent denial opens the app's settings page.
 */
@Composable
private fun rememberLocalNetworkPermission(onResult: (Boolean) -> Unit): LocalNetworkPermission {
    val context = LocalContext.current
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.CINNAMON_BUN) {
        LaunchedEffect(Unit) { onResult(true) }
        return remember { LocalNetworkPermission(granted = true, request = {}) }
    }
    val permission = Manifest.permission.ACCESS_LOCAL_NETWORK
    var granted by remember { mutableStateOf(isGranted(context, permission)) }
    var asked by rememberSaveable { mutableStateOf(false) }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { ok ->
        granted = ok
        onResult(ok)
    }
    LaunchedEffect(Unit) {
        onResult(granted)
        if (!granted && !asked) {
            asked = true
            launcher.launch(permission)
        }
    }
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) {
        val now = isGranted(context, permission)
        if (now != granted) {
            granted = now
            onResult(now)
        }
    }
    val activity = context.findActivity()
    return LocalNetworkPermission(granted) {
        val canAsk = activity?.shouldShowRequestPermissionRationale(permission) == true
        if (!asked || canAsk) {
            asked = true
            launcher.launch(permission)
        } else {
            val intent = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null))
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            try {
                context.startActivity(intent)
            } catch (e: ActivityNotFoundException) {
                // No settings app (some kiosk builds): nothing more we can do.
            }
        }
    }
}

private fun isGranted(context: Context, permission: String): Boolean =
    ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED

private tailrec fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.findActivity()
    else -> null
}
