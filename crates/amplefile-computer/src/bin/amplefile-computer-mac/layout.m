// Apple virtual keys are positions, not letters. Translate each printable
// shortcut against the layout currently selected by the person.
#import <Carbon/Carbon.h>
static bool lookup(TISInputSourceRef source, uint32_t scalar, bool command, uint16_t *out, bool *shift) {
    if (!source) return false;
    CFDataRef data = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData);
    bool found = false;
    if (data) {
        const UCKeyboardLayout *layout = (const UCKeyboardLayout *)CFDataGetBytePtr(data);
        for (int level = 0; level < 2 && !found; ++level) {
            for (uint16_t code = 0; code < 128; ++code) {
                // Never use a numeric keypad or an editing/function key for a printable shortcut.
                if (code > kVK_ANSI_Grave && code != kVK_ISO_Section && code != kVK_JIS_Yen && code != kVK_JIS_Underscore) continue;
                UInt32 state = 0;
                UniChar buffer[4];
                UniCharCount count = 0;
                OSStatus result = UCKeyTranslate(layout, code, kUCKeyActionDisplay,
                    ((level ? shiftKey : 0) | (command ? cmdKey : 0)) >> 8, LMGetKbdType(), kUCKeyTranslateNoDeadKeysMask,
                    &state, 4, &count, buffer);
                if (result == noErr && count == 1 && buffer[0] == scalar) {
                    *out = code;
                    *shift = level != 0;
                    found = true;
                    break;
                }
            }
        }
    }
    CFRelease(source);
    return found;
}

bool af_layout_key(uint32_t scalar, bool command, uint16_t *out, bool *shift) {
    // Command can select another key map (e.g. Dvorak-QWERTY ⌘).
    // Some maps suppress Shift under Command. Resolve shifted punctuation
    // on the base map in that case, while still posting Command.
    if (lookup(TISCopyCurrentKeyboardLayoutInputSource(), scalar, command, out, shift)) return true;
    if (!command) return false;
    return lookup(TISCopyCurrentKeyboardLayoutInputSource(), scalar, false, out, shift) ||
           lookup(TISCopyCurrentASCIICapableKeyboardLayoutInputSource(), scalar, true, out, shift) ||
           lookup(TISCopyCurrentASCIICapableKeyboardLayoutInputSource(), scalar, false, out, shift);
}
