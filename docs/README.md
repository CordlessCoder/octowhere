# Documentation

Start with the [project's README](../README.md) for what octowhere is.

## Guides

| Document | Read it to |
| --- | --- |
| [Architecture](architecture.md) | Find your way around the software, and see why it is built this way |
| [The mesh](mesh.md) | Understand the radio protocol without reading its whole specification |
| [Hardware](hardware.md) | See the parts, how they connect, and the faults we had to find |
| [Verification](verification.md) | Judge what is tested, measured, simulated only, or unknown |
| [Building](building.md) | Build, flash, test and simulate |
| [First run on two boards](board-checklist.md) | Check on real boards what has only run on a PC |
| [Measuring the power draw](power-measuring.md) | Find where the battery's charge goes, with a power analyser |

## Reference

| Document | Holds |
| --- | --- |
| [Mesh protocol](../context/LORA-PROTOCOL.md) | The protocol's full design, with the reason and date of each decision |
| [Hardware notes](hardware-notes.md) | Every hardware finding, and the pin map |
| [Datasheets](datasheets/README.md) | The parts' datasheets and where each came from |
| [Measurement logs](logs) | Recordings from the boards and the simulator, each folder with what it showed |
| [Screen design brief](../context/SCREEN-DESIGN-BRIEF.md) | How each screen behaves, and what drawing costs |
| [Design decisions](../context/design/DECISIONS.md) | What was settled about how the screens look |
| [Driver comparison](../context/driver-comparison-2026-10-06.md) | Why the drivers are our own rather than crates.io's |
| [Power investigation](../context/POWER-INVESTIGATION.md) | What the parts should draw, and what light sleep needs |
| [Backlog](../context/BACKLOG.md) | Open work |

[`AGENTS.md`](../AGENTS.md) is the detailed working reference for changing the code. It is written
for coding agents, and is the most complete account of the firmware's internals.

The pictures in [`images/`](images) are drawn by the firmware's own code.
[`tools/readme-images.py`](../tools/readme-images.py) makes them again.
