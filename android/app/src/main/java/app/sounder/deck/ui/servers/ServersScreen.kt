package app.sounder.deck.ui.servers

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Computer
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Keyboard
import androidx.compose.material.icons.filled.QrCodeScanner
import androidx.compose.material.icons.filled.Wifi
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.sounder.deck.R
import app.sounder.deck.client.ServerCredentials
import app.sounder.deck.discovery.DiscoveredServer
import app.sounder.deck.protocol.PROTOCOL_VERSION
import app.sounder.deck.ui.DeckViewModel
import app.sounder.deck.ui.theme.OkGreen
import app.sounder.deck.ui.theme.WarnAmber

/** Saved desktops, desktops found on the network, and the entry points to pairing. */
@Composable
fun ServersScreen(
    vm: DeckViewModel,
    snackbar: SnackbarHostState,
    localNetworkDenied: Boolean,
    onGrantLocalNetwork: () -> Unit,
) {
    val servers by vm.servers.collectAsStateWithLifecycle()
    val discovered by vm.discovered.collectAsStateWithLifecycle()
    val pairing by vm.pairing.collectAsStateWithLifecycle()
    var forgetting by remember { mutableStateOf<ServerCredentials?>(null) }
    val pairedIds = servers.map { it.serverId }.toSet()

    Scaffold(
        snackbarHost = { SnackbarHost(snackbar) },
        topBar = { TopAppBar(title = { Text(stringResource(R.string.servers_title)) }) },
        bottomBar = {
            Surface(tonalElevation = 3.dp) {
                Row(
                    Modifier.fillMaxWidth().navigationBarsPadding().padding(12.dp),
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Button(onClick = vm::openScanner, modifier = Modifier.weight(1f)) {
                        Icon(Icons.Filled.QrCodeScanner, null)
                        Spacer(Modifier.width(8.dp))
                        Text(stringResource(R.string.servers_scan))
                    }
                    OutlinedButton(onClick = vm::startManualPairing, modifier = Modifier.weight(1f)) {
                        Icon(Icons.Filled.Keyboard, null)
                        Spacer(Modifier.width(8.dp))
                        Text(stringResource(R.string.servers_manual))
                    }
                }
            }
        },
    ) { padding ->
        LazyColumn(Modifier.padding(padding).fillMaxSize()) {
            if (localNetworkDenied) {
                item(key = "lan-denied") {
                    Card(
                        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.errorContainer),
                        modifier = Modifier.fillMaxWidth().padding(12.dp),
                    ) {
                        Column(Modifier.padding(16.dp)) {
                            Text(
                                stringResource(R.string.servers_local_network_denied),
                                color = MaterialTheme.colorScheme.onErrorContainer,
                            )
                            TextButton(onClick = onGrantLocalNetwork) { Text(stringResource(R.string.servers_grant)) }
                        }
                    }
                }
            }

            item(key = "h-paired") { SectionHeader(stringResource(R.string.servers_paired)) }
            if (servers.isEmpty()) {
                item(key = "paired-empty") {
                    Text(
                        stringResource(R.string.servers_empty),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                    )
                }
            }
            items(servers, key = { "s-" + it.serverId }) { s ->
                ListItem(
                    headlineContent = { Text(s.serverName.ifEmpty { s.hosts.firstOrNull().orEmpty() }) },
                    supportingContent = { Text(stringResource(R.string.servers_hosts, s.hosts.joinToString(", "), s.port)) },
                    leadingContent = { Icon(Icons.Filled.Computer, null) },
                    trailingContent = {
                        IconButton(onClick = { forgetting = s }) {
                            Icon(Icons.Filled.Delete, stringResource(R.string.action_forget))
                        }
                    },
                    modifier = Modifier.clickable { if (s.hasToken) vm.openServer(s) else vm.repair(s) },
                )
            }

            item(key = "h-nearby") { SectionHeader(stringResource(R.string.servers_nearby)) }
            if (discovered.isEmpty() && !localNetworkDenied) {
                item(key = "nearby-empty") {
                    Row(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                        CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                        Spacer(Modifier.width(12.dp))
                        Text(
                            stringResource(R.string.servers_searching),
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }
            items(discovered, key = { "d-" + it.serviceName }) { d ->
                DiscoveredRow(d, paired = d.serverId != null && d.serverId in pairedIds, onClick = { vm.onDiscoveredTapped(d) })
            }
            item(key = "bottom-space") { Spacer(Modifier.height(24.dp)) }
        }
    }

    forgetting?.let { s ->
        AlertDialog(
            onDismissRequest = { forgetting = null },
            title = { Text(stringResource(R.string.servers_forget_title, s.serverName.ifEmpty { s.hosts.firstOrNull().orEmpty() })) },
            text = { Text(stringResource(R.string.servers_forget_body)) },
            confirmButton = {
                TextButton(onClick = {
                    forgetting = null
                    vm.forgetServer(s)
                }) { Text(stringResource(R.string.action_forget)) }
            },
            dismissButton = { TextButton(onClick = { forgetting = null }) { Text(stringResource(R.string.action_cancel)) } },
        )
    }

    PairingDialogs(
        state = pairing,
        actions = PairingActions(
            onFormChange = vm::updateManualForm,
            onSubmitForm = vm::submitManualForm,
            onConfirmFingerprint = vm::confirmFingerprint,
            onConfirmLink = vm::confirmLink,
            onBackToForm = vm::backToManualForm,
            onScanAgain = vm::openScanner,
            onDismiss = vm::dismissPairing,
        ),
    )
}

@Composable
private fun SectionHeader(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.titleSmall,
        color = MaterialTheme.colorScheme.primary,
        modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 16.dp, bottom = 4.dp),
    )
}

@Composable
private fun DiscoveredRow(d: DiscoveredServer, paired: Boolean, onClick: () -> Unit) {
    val incompatible = d.proto != null && d.proto != PROTOCOL_VERSION
    ListItem(
        headlineContent = { Text(d.name) },
        supportingContent = {
            Column {
                Text(stringResource(R.string.servers_hosts, d.hosts.joinToString(", "), d.port))
                when {
                    incompatible -> Text(
                        stringResource(R.string.servers_badge_incompatible),
                        color = WarnAmber,
                        style = MaterialTheme.typography.labelMedium,
                    )
                    paired -> Text(
                        stringResource(R.string.servers_badge_paired),
                        color = OkGreen,
                        style = MaterialTheme.typography.labelMedium,
                    )
                }
            }
        },
        leadingContent = { Icon(Icons.Filled.Wifi, null) },
        modifier = Modifier.clickable(onClick = onClick),
    )
}
