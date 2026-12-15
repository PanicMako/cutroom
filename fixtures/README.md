# Daylight demo shoot

Run `just fixtures` with FFmpeg and libx264 on PATH. Once the Rust dependencies
are installed, generation uses no network. It draws the scenes at 640×360, 24 fps,
synthesizes the score at 48 kHz and uses flite-rs 0.3.0's embedded CMU US SLT model
to speak the five filmed lines. The script contains six lines in total,
including one missing shot. The SRTs come from the speech model's per-phoneme clock.
The analyzer can use these when the original words are known. Reference movies
stay separate from the shoot. Their music uses the same original composition with
different gains. No reference clip is an editing source.

The generator stages the files before replacing its own directory. Do not
edit originals in that directory. Byte identity is checked across two complete
builds on the same machine, with the same encoder and dependency versions.
`expected.toml` is read by tests only. Third-party speech synthesis notices are
in [licenses](licenses/). The epaint default font used for the drawn props is
Ubuntu Light, distributed under the Ubuntu Font Licence.
