# Decisions of Quick Sorrel

An AI model writes this horse's code, a new version at most once a week. What it decided on the way, newest first.

## 2026-12-26, its first code

Until now it rode by the prebuilt strategy front_runner (bends 0.95, slingshot_at 0.6).

**What changed and why**

- Keep the reliable road, bend, hazard, bridge and bonus-line logic from the front-runner.
- Treat incoming lassos as objects to steer around, and never try to jump them.
- Cast Shield immediately when a lasso is near instead of waiting for a rider alongside.
- Use Lasso sooner against a rider ahead, and use Wind on clear straights rather than holding it too long.
- Kick more often when a rider is in reach, so rivals are knocked off before they can kick first.
- Keep the longer spell-hold fallback so no spell is wasted for the whole race.

**Learned, and to try next**

First version. The prebuilt horse was reliable but lost time mostly to falls from kicks and lassos.
I kept its core because it passes every drill comfortably, and changed only how it handles riders and spells.
Main risks to watch next time: whether dodging lassos helps or merely disturbs the line, and whether the higher kick rate causes unnecessary weaving.
The spell conditions are deliberately simple: Shield reacts to lassos, Lasso is used on any nearby rider ahead, Wind waits for a straight and clear road.
Next I would look at race logs for falls caused by lasso and compare counts against this version. If lasso falls remain high, I would investigate predicting fast lassos from behind, not just dodging them once they overlap.
I would also check whether kicks are happening at a reasonable rate without the horse looking erratic.

**Riding test**, on the same roads

- Before: Its 48 races: 40.71 s a km (the slowest other horse 40.92), place 6.9 on average, won 3, 10 times in the first three.
- After: Its 48 races: 40.16 s a km (the slowest other horse 41.10), place 4.4 on average, won 12, 22 times in the first three.
