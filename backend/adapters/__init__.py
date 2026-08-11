"""Anti-Corruption Layer: port implementations (BC-7/BC-8).

Native media decoders (Pillow, pillow-heif, rawpy, PyAV) are imported LAZILY so
the package imports cleanly even when a wheel is absent (SPEC §8.1.5 graceful
skip). Never import them at module top level.
"""
