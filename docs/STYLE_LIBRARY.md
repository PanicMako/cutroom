# Style Library

Users bring the channels and videos they love, and Cutroom learns *how* those videos are
edited, never *what's in them*.

## Input
- The user drops reference video files, or a folder. Optional: a name ("HTX Studio style").
- Links: the user may paste a URL for their own notes, but Cutroom **does not download from
  YouTube or other platforms**. The UI says: "Drop the video files you want to learn from."

## StyleCard (JSON, derived metrics only)
```json
{
  "id": "uuid", "name": "Fast tech", "source_count": 4,
  "pacing": { "median_shot_s": 1.4, "p90_shot_s": 3.2, "cuts_per_min": 38 },
  "hook": { "first_cut_s": 0.6, "text_on_screen_in_first_3s": true, "pattern": "question|bold_claim|result_first" },
  "captions": { "present": true, "words_per_line": 3, "position": "center_lower", "animation": "pop", "case": "upper" },
  "camera": { "punch_in_rate_per_min": 6, "zoom_ease": "fast_out" },
  "transitions": { "hard_cut_ratio": 0.9, "whip_ratio": 0.05, "other": 0.05 },
  "color": { "contrast": 0.7, "saturation": 0.6, "warmth": 0.1 },
  "audio": { "music_energy": 0.8, "sfx_per_min": 12, "music_ducking_db": -12 },
  "length_s": { "typical": 58 },
  "broll_cover_ratio": 0.45
}
```
A schema test enforces that a card never contains pixels, audio, transcript text or file paths.

## Usage
- Brief → pick cards, set a strength from 0 to 1, and blend with weights (linear on numeric
  fields; categorical fields come from the higher-weighted card).
- The planner and agent prompts get the blended card as constraints. `verify-outputs` checks
  that the generated edit's measured pacing is within ±25% of the target at strength 1.
- Starter cards: Fast tech, Calm cinematic, Energetic reel, Clean product demo.
- Taste profile: a personal card nudged by the user's choices (picked version +, rejected −,
  comments like "faster" adjust pacing).
