package app.sounder.deck.ui.servers

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.sounder.deck.R
import app.sounder.deck.pairing.ManualEntry
import app.sounder.deck.pairing.PairingCode
import app.sounder.deck.protocol.DEFAULT_PORT
import app.sounder.deck.security.Fingerprint
import app.sounder.deck.ui.ManualForm
import app.sounder.deck.ui.PairingUi
import app.sounder.deck.ui.components.Messages
import app.sounder.deck.ui.theme.PanicRed

/** Callbacks of the pairing flow dialogs. */
data class PairingActions(
    val onFormChange: (ManualForm) -> Unit,
    val onSubmitForm: () -> Unit,
    val onConfirmFingerprint: () -> Unit,
    val onConfirmLink: () -> Unit,
    val onBackToForm: () -> Unit,
    val onScanAgain: () -> Unit,
    val onDismiss: () -> Unit,
)

/** Renders whichever pairing step [state] is in (nothing for [PairingUi.Hidden]). */
@Composable
fun PairingDialogs(state: PairingUi, actions: PairingActions) {
    when (state) {
        PairingUi.Hidden -> Unit
        is PairingUi.Manual -> ManualDialog(state.form, actions)
        is PairingUi.Probing -> ProgressDialog(
            text = stringResource(R.string.pair_probing, state.form.hosts.ifBlank { "…" }),
            onCancel = actions.onBackToForm,
        )
        is PairingUi.ConfirmFingerprint -> FingerprintDialog(state, actions)
        is PairingUi.ProbeFailed -> AlertDialog(
            onDismissRequest = actions.onDismiss,
            title = { Text(stringResource(R.string.pair_probe_failed_title)) },
            text = { Text(stringResource(R.string.pair_probe_failed_body, state.message)) },
            confirmButton = { TextButton(onClick = actions.onBackToForm) { Text(stringResource(R.string.action_back)) } },
            dismissButton = { TextButton(onClick = actions.onDismiss) { Text(stringResource(R.string.action_cancel)) } },
        )
        is PairingUi.ConfirmLink -> {
            val p = state.payload
            val name = p.serverName.ifEmpty { p.hosts.firstOrNull().orEmpty() }
            AlertDialog(
                onDismissRequest = actions.onDismiss,
                title = { Text(stringResource(R.string.pair_link_title, name)) },
                text = {
                    Column {
                        Text(stringResource(R.string.pair_link_body, name, p.hosts.joinToString(", ")))
                        Spacer(Modifier.height(12.dp))
                        Text(
                            Fingerprint.short(p.certSha256),
                            fontFamily = FontFamily.Monospace,
                            style = MaterialTheme.typography.titleMedium,
                        )
                    }
                },
                confirmButton = { TextButton(onClick = actions.onConfirmLink) { Text(stringResource(R.string.pair_link_ok)) } },
                dismissButton = { TextButton(onClick = actions.onDismiss) { Text(stringResource(R.string.action_cancel)) } },
            )
        }
        is PairingUi.InProgress -> ProgressDialog(
            text = stringResource(R.string.pair_in_progress, state.serverName) +
                if (state.retrying) "\n" + stringResource(R.string.pair_retrying) else "",
            onCancel = actions.onDismiss,
        )
        is PairingUi.Failed -> {
            val context = LocalContext.current
            AlertDialog(
                onDismissRequest = actions.onDismiss,
                title = { Text(Messages.stopTitle(context, state.reason)) },
                text = { Text(Messages.stopBody(context, state.reason, state.retryForm?.serverName.orEmpty())) },
                confirmButton = {
                    if (state.retryForm != null) {
                        TextButton(onClick = actions.onBackToForm) { Text(stringResource(R.string.pair_try_again)) }
                    } else {
                        TextButton(onClick = actions.onScanAgain) { Text(stringResource(R.string.pair_scan_again)) }
                    }
                },
                dismissButton = { TextButton(onClick = actions.onDismiss) { Text(stringResource(R.string.action_close)) } },
            )
        }
    }
}

@Composable
private fun ManualDialog(form: ManualForm, actions: PairingActions) {
    val problems = form.problems
    AlertDialog(
        onDismissRequest = actions.onDismiss,
        title = { Text(stringResource(R.string.pair_manual_title)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    if (form.serverName.isNotEmpty()) {
                        stringResource(R.string.pair_manual_for, form.serverName)
                    } else {
                        stringResource(R.string.pair_manual_hint)
                    },
                    style = MaterialTheme.typography.bodyMedium,
                )
                val hostError = when {
                    ManualEntry.Problem.NoHost in problems -> stringResource(R.string.pair_err_no_host)
                    ManualEntry.Problem.BadHost in problems -> stringResource(R.string.pair_err_bad_host)
                    else -> null
                }
                OutlinedTextField(
                    value = form.hosts,
                    onValueChange = { actions.onFormChange(form.copy(hosts = it)) },
                    label = { Text(stringResource(R.string.pair_field_host)) },
                    placeholder = { Text("192.168.1.20") },
                    singleLine = true,
                    isError = hostError != null,
                    supportingText = hostError?.let { { Text(it) } },
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Next),
                    modifier = Modifier.fillMaxWidth(),
                )
                val portError = if (ManualEntry.Problem.BadPort in problems) stringResource(R.string.pair_err_bad_port) else null
                OutlinedTextField(
                    value = form.port,
                    onValueChange = { v -> actions.onFormChange(form.copy(port = v.filter { it.isDigit() }.take(5))) },
                    label = { Text(stringResource(R.string.pair_field_port)) },
                    placeholder = { Text(DEFAULT_PORT.toString()) },
                    singleLine = true,
                    isError = portError != null,
                    supportingText = portError?.let { { Text(it) } },
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Next),
                    modifier = Modifier.fillMaxWidth(),
                )
                val codeError = if (ManualEntry.Problem.BadCode in problems) stringResource(R.string.pair_err_bad_code) else null
                OutlinedTextField(
                    value = form.code,
                    onValueChange = { actions.onFormChange(form.copy(code = PairingCode.sanitizeTyping(it))) },
                    label = { Text(stringResource(R.string.pair_field_code)) },
                    placeholder = { Text("ABCD2345") },
                    singleLine = true,
                    isError = codeError != null,
                    supportingText = codeError?.let { { Text(it) } },
                    textStyle = MaterialTheme.typography.titleMedium.copy(fontFamily = FontFamily.Monospace, letterSpacing = 2.sp),
                    keyboardOptions = KeyboardOptions(
                        capitalization = KeyboardCapitalization.Characters,
                        autoCorrectEnabled = false,
                        keyboardType = KeyboardType.Ascii,
                        imeAction = ImeAction.Done,
                    ),
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        },
        confirmButton = { TextButton(onClick = actions.onSubmitForm) { Text(stringResource(R.string.action_continue)) } },
        dismissButton = { TextButton(onClick = actions.onDismiss) { Text(stringResource(R.string.action_cancel)) } },
    )
}

@Composable
private fun FingerprintDialog(state: PairingUi.ConfirmFingerprint, actions: PairingActions) {
    AlertDialog(
        onDismissRequest = actions.onBackToForm,
        title = { Text(stringResource(R.string.pair_confirm_title)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                Text(stringResource(R.string.pair_confirm_body))
                Spacer(Modifier.height(12.dp))
                Text(
                    Fingerprint.short(state.fingerprint),
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.Bold,
                    fontSize = 28.sp,
                    modifier = Modifier.align(Alignment.CenterHorizontally),
                )
                Spacer(Modifier.height(12.dp))
                Text(
                    stringResource(R.string.pair_confirm_full),
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                for (line in Fingerprint.displayLines(state.fingerprint)) {
                    Text(line, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall)
                }
                Text(
                    state.host,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                if (state.prefixMismatch) {
                    Spacer(Modifier.height(12.dp))
                    Text(stringResource(R.string.pair_confirm_mismatch), color = PanicRed, style = MaterialTheme.typography.bodyMedium)
                }
            }
        },
        confirmButton = {
            TextButton(onClick = actions.onConfirmFingerprint) { Text(stringResource(R.string.pair_confirm_ok)) }
        },
        dismissButton = { TextButton(onClick = actions.onBackToForm) { Text(stringResource(R.string.action_back)) } },
    )
}

@Composable
private fun ProgressDialog(text: String, onCancel: () -> Unit) {
    AlertDialog(
        onDismissRequest = onCancel,
        text = {
            Row(verticalAlignment = Alignment.CenterVertically) {
                CircularProgressIndicator(Modifier.size(28.dp))
                Spacer(Modifier.width(16.dp))
                Text(text, style = MaterialTheme.typography.bodyLarge)
            }
        },
        confirmButton = {},
        dismissButton = { TextButton(onClick = onCancel) { Text(stringResource(R.string.action_cancel)) } },
    )
}
