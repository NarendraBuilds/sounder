package app.sounder.deck.ui.deck

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Clear
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.FilterList
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.InputChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import app.sounder.deck.R
import app.sounder.deck.client.ClipPlayback
import app.sounder.deck.filter.FacetFilter
import app.sounder.deck.filter.FilterSpec
import app.sounder.deck.library.LibraryState
import app.sounder.deck.protocol.DeckClip
import app.sounder.deck.protocol.FacetDef
import app.sounder.deck.ui.components.Haptics
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Callbacks of the Browse tab. */
data class BrowseActions(
    val onSearch: (String) -> Unit,
    val onToggleFacet: (facet: String, value: String) -> Unit,
    val onClearFacet: (String) -> Unit,
    val onClearFacets: () -> Unit,
    val onOpenFilters: () -> Unit,
)

/** Local search + facet filtering over every clip of the library. */
@Composable
fun BrowseTab(
    library: LibraryState,
    spec: FilterSpec,
    results: List<DeckClip>,
    playback: Map<String, ClipPlayback>,
    previewingClipId: String?,
    preferredColumns: Int,
    haptics: Haptics,
    actions: BrowseActions,
    onPlay: (DeckClip) -> Unit,
    onRelease: (DeckClip) -> Unit,
    onMenu: (DeckClip) -> Unit,
) {
    Column(Modifier.fillMaxSize()) {
        Row(Modifier.padding(horizontal = 10.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(
                value = spec.text,
                onValueChange = actions.onSearch,
                singleLine = true,
                placeholder = { Text(stringResource(R.string.browse_search_hint)) },
                leadingIcon = { Icon(Icons.Filled.Search, null) },
                trailingIcon = {
                    if (spec.text.isNotEmpty()) {
                        IconButton(onClick = { actions.onSearch("") }) {
                            Icon(Icons.Filled.Clear, stringResource(R.string.browse_clear_search))
                        }
                    }
                },
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                modifier = Modifier.weight(1f),
            )
            if (library.taxonomy.isNotEmpty()) {
                val count = spec.selectedCount
                IconButton(onClick = actions.onOpenFilters) {
                    BadgedBox(badge = { if (count > 0) Badge { Text(count.toString()) } }) {
                        Icon(
                            Icons.Filled.FilterList,
                            if (count > 0) {
                                stringResource(R.string.browse_filters_count, count)
                            } else {
                                stringResource(R.string.browse_filters)
                            },
                        )
                    }
                }
            }
        }
        ActiveFacetChips(library.taxonomy, spec, actions)
        Text(
            stringResource(R.string.browse_results, results.size),
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(horizontal = 14.dp),
        )
        TileGrid(
            clips = results,
            playback = playback,
            previewingClipId = previewingClipId,
            preferredColumns = preferredColumns,
            haptics = haptics,
            emptyText = stringResource(R.string.browse_no_results),
            onPlay = onPlay,
            onRelease = onRelease,
            onMenu = onMenu,
            modifier = Modifier.weight(1f),
        )
    }
}

@Composable
private fun ActiveFacetChips(taxonomy: List<FacetDef>, spec: FilterSpec, actions: BrowseActions) {
    if (spec.selectedCount == 0) return
    val labels = FacetFilter.labelIndex(taxonomy)
    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 10.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        for ((facet, values) in spec.selected) {
            for (v in values.sorted()) {
                val label = labels[facet]?.get(v) ?: v
                val remove = stringResource(R.string.browse_remove_filter, label)
                InputChip(
                    selected = true,
                    onClick = { actions.onToggleFacet(facet, v) },
                    label = { Text(label) },
                    trailingIcon = { Icon(Icons.Filled.Close, remove, Modifier.size(16.dp)) },
                )
            }
        }
        TextButton(onClick = actions.onClearFacets) { Text(stringResource(R.string.browse_clear_filters)) }
    }
}

/**
 * Facet filter sheet: chips per facet (AND across facets, OR within one), with live per-value counts.
 * Facets scoped to categories (`shownForCategories`) appear once a matching category is chosen.
 */
@Composable
fun FilterSheet(
    library: LibraryState,
    spec: FilterSpec,
    actions: BrowseActions,
    onDismiss: () -> Unit,
) {
    val visible = FacetFilter.visibleFacets(library.taxonomy, spec)
    val counts by produceState<Map<String, Map<String, Int>>>(emptyMap(), library, spec) {
        value = withContext(Dispatchers.Default) {
            val clips = library.allClipsByName
            visible.associate { def -> def.facet to FacetFilter.valueCounts(clips, spec, def.facet, library.taxonomy) }
        }
    }
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(
            Modifier
                .navigationBarsPadding()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp)
                .padding(bottom = 16.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(stringResource(R.string.browse_filters), style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f))
                if (spec.selectedCount > 0) {
                    TextButton(onClick = actions.onClearFacets) { Text(stringResource(R.string.browse_clear_filters)) }
                }
            }
            for (def in visible) {
                val values = FacetFilter.visibleValues(def, spec)
                if (values.isEmpty()) continue
                Spacer(Modifier.height(10.dp))
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(def.label, style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f))
                    if (spec.selected[def.facet].orEmpty().isNotEmpty()) {
                        TextButton(onClick = { actions.onClearFacet(def.facet) }) {
                            Text(stringResource(R.string.browse_clear_filters))
                        }
                    }
                }
                val facetCounts = counts[def.facet]
                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    for (v in values) {
                        val selected = spec.isSelected(def.facet, v.id)
                        val n = facetCounts?.get(v.id)
                        val text = buildString {
                            if (!v.emoji.isNullOrEmpty()) append(v.emoji).append(' ')
                            append(v.label)
                            if (n != null) append(" (").append(n).append(')')
                        }
                        FilterChip(
                            selected = selected,
                            onClick = { actions.onToggleFacet(def.facet, v.id) },
                            label = { Text(text) },
                            enabled = selected || n == null || n > 0,
                        )
                    }
                }
            }
        }
    }
}
