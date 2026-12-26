/// Expand YouTube `:shortcode:` custom emoji aliases into Unicode glyphs where possible,
/// and render unknown channel-specific custom emoji as clean `[name]` chips.
pub fn expand_shortcodes(input: &str) -> String {
    if !input.contains(':') {
        return input.to_string();
    }

    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(start) = rest.find(':') {
        out.push_str(&rest[..start]);
        let after_colon = &rest[start + 1..];

        if let Some(end) = after_colon.find(':') {
            let candidate = &after_colon[..end];
            if is_valid_shortcode(candidate) {
                out.push_str(&shortcode_to_glyph(candidate));
                rest = &after_colon[end + 1..];
                continue;
            }
        }

        out.push(':');
        rest = after_colon;
    }

    out.push_str(rest);
    out
}

fn is_valid_shortcode(s: &str) -> bool {
    if s.is_empty() || s.len() > 48 {
        return false;
    }
    let valid_chars = s
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+'));
    let has_alpha = s.bytes().any(|b| b.is_ascii_alphabetic());
    valid_chars && (has_alpha || matches!(s, "100" | "+1" | "-1"))
}

fn shortcode_to_glyph(name: &str) -> String {
    let cleaned = name.trim_start_matches('_').to_ascii_lowercase();
    if let Some(glyph) = lookup_youtube_emoji(&cleaned) {
        return glyph.to_string();
    }
    let normalized = cleaned.replace('_', "-");
    if normalized.len() > 16 {
        format!("[{}…]", &normalized[..15])
    } else {
        format!("[{normalized}]")
    }
}

fn lookup_youtube_emoji(name: &str) -> Option<&'static str> {
    Some(match name {
        "hand-pink-waving" | "wave" => "👋",
        "face-blue-smiling" | "smile" => "😄",
        "face-fuchsia-poop-shape" | "poop" => "💩",
        "face-orange-frowning" | "frown" => "☹️",
        "face-purple-crying" | "face-blue-tears" | "cry" => "😢",
        "face-turquoise-covering-eyes" => "🙈",
        "face-green-smiling" | "blush" => "😊",
        "face-orange-biting-nails" => "😬",
        "face-orange-wide-eyes" | "face-red-surprised" | "wow" => "😲",
        "face-orange-raised-eyebrow" | "face-purple-raised-eyebrow" => "🤨",
        "face-turquoise-drinking-coffee" => "☕",
        "face-blue-wide-eyes" => "😳",
        "face-fuchsia-wide-eyes" => "🤩",
        "face-green-hearts" | "heart_eyes" => "😍",
        "face-fuchsia-tongue-out" | "face-blue-tongue" => "😛",
        "face-orange-wink" | "wink" => "😉",
        "face-blue-rolling-eyes" => "🙄",
        "face-blue-laughing" | "joy" | "laughing" => "😁",
        "face-blue-sweating" | "sweat_smile" => "😅",
        "face-blue-speechless" => "😶",
        "face-blue-thinking" | "thinking-face" | "thinking" => "🤔",
        "face-blue-sleeping" => "😴",
        "face-blue-yawning" => "🥱",
        "face-blue-star-eyes" => "🤩",
        "face-purple-smiling" => "🙂",
        "face-purple-angry" | "face-red-angry" | "angry" => "😡",
        "face-red-heart-shape" | "heart" | "red_heart" => "❤️",
        "face-red-droopy-eyes" => "😞",
        "face-red-droopy-eyes-flushed" => "😳",
        "face-red-smiling" | "face-pink-smiling" => "😊",
        "face-orange-drooling" => "🤤",
        "face-orange-festive" | "party" => "🥳",
        "face-pink-tears" => "🥹",
        "face-pink-heart" => "🥰",
        "eyes-purple-crying" | "sob" => "😭",
        "eyes-orange-wide" | "eyes-turquoise-looking" | "eyes" => "👀",
        "mouth-turquoise-open" => "😮",
        "heart-pink-growing" => "💗",
        "heart-red-broken" => "💔",
        "heart-red-gift" => "💝",
        "person-turquoise-playing" => "🎮",
        "person-blue-running" => "🏃",
        "person-orange-dancing" => "💃",
        "person-pink-hugging" => "🤗",
        "yougotthis" | "muscle" => "💪",
        "whoops" => "🤦",
        "ohmy" => "😱",
        "yay" | "tada" => "🎉",
        "thanks" | "pray" => "🙏",
        "fire" => "🔥",
        "100" => "💯",
        "thumbsup" | "+1" => "👍",
        "thumbsdown" | "-1" => "👎",
        "clap" => "👏",
        "rocket" => "🚀",
        "star" => "⭐",
        "sparkles" => "✨",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::expand_shortcodes;

    #[test]
    fn expands_known_and_custom_shortcodes() {
        assert_eq!(
            expand_shortcodes("hello :fire: :_custom_emote: world"),
            "hello 🔥 [custom-emote] world"
        );
        assert_eq!(expand_shortcodes("12:34:56 normal"), "12:34:56 normal");
    }
}
