# Clipboard Keeper user guide

## Find and paste an item

Click the menu bar icon and type in the search field. Search covers the full
text of each item, including lines beyond the preview. It ignores case unless
you enable **Settings → Menu → Match case**.

| Action | Default control |
| --- | --- |
| Focus the search field | ⌘F |
| Select a result | ↑ or ↓ |
| Paste the selected item | Return or click the item |
| Delete the selected item without confirmation | ⇧⌫ |
| Open Settings | ⌘, |
| Close the menu | Esc |

Hover over an item for three seconds to see its preview beside the menu.
Adjust **Settings → Menu → Hover preview** in tenths of a second, or set it to
zero to turn previews off. To copy items for manual pasting, turn off
**Paste when selecting from the menu**.

Deleting an item keeps the current search. The trash button clears the **entire
history**, even when a filter is active. Both actions leave the system clipboard
unchanged.

## Browse with the keyboard

Press **⇧⌘V** to open the preview card. Keep holding Shift and Command to browse.
Release both keys to paste the selected item. To release the keys before
browsing, enable
**Settings → Card → Keep the card open after key release**.

| Action | Default control |
| --- | --- |
| Move to a newer or older item | ← or ↑ for newer, → or ↓ for older |
| Jump to the newest or oldest item | Home or End |
| Move ten items at a time | Page Up or Page Down |
| Select one of the first ten items | 1 through 9, then 0 for the tenth |
| Paste | Return or double-click |
| Copy without pasting | Fn + Return or keypad Enter |
| Delete the current item | ⌫ |
| Cancel | Esc |

In **Settings → Hotkeys**, click a shortcut and press a new combination.
Press **Esc** to cancel recording. You can disable the menu deletion shortcut
in **Settings → Menu**.

**Settings → Card** controls navigation, image previews, and the text preview
limit. **Settings → Appearance** controls the card size, text size, opacity,
and details such as the source app and copy time. Shortening a preview leaves
the full clipboard item available for pasting.

## Manage history

Clipboard Keeper starts watching for changes when it opens. By default, it
checks once a second and keeps the 40 most recent items. If several copies
occur between checks, only the last one is available. The source icon reflects
the app in front when Clipboard Keeper detects the change.

In **Settings → General**, adjust **Check clipboard** or change **Remember**.
Lowering the limit discards the oldest items immediately. Clipboard Keeper skips
consecutive duplicates by default. With **Remove duplicates** enabled, each new
copy replaces earlier entries with the same formats and bytes.

## Save history

Choose when to save your history in **Settings → General → Save history**.

| Option | Behavior |
| --- | --- |
| Never | Removes the saved history and keeps the current session in memory. |
| On exit (default) | Saves when you quit normally. A forced quit can lose changes. |
| After each clip | Saves after additions, deletions, and changes to the order of items. |

History can include sensitive content such as copied passwords. Clipboard Keeper
encrypts saved items with AES-256-GCM and stores the key in the macOS keychain.
The local database is at
`~/Library/Application Support/io.github.ivan-mezentsev.clipboard-keeper/history.sqlite3`.

If the key is missing, access is denied, or decryption fails, Clipboard Keeper
resets the history with a new key without prompting. If the keychain is
temporarily locked, the app leaves the saved history in place and keeps the
current session in memory.
