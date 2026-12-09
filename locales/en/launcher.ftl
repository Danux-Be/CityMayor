# The launcher (citymayor-launcher): a small window that starts the game.

launcher-title = Launcher
launcher-minimise = Minimise
launcher-maximise = Maximise
launcher-close = Close

## Navigation

launcher-nav-home = Home
launcher-nav-graphics = Graphics
launcher-nav-updates = Updates
launcher-nav-settings = Settings
launcher-github = GitHub

## Home

launcher-home-title = Build the city of your dreams
launcher-home-subtitle = Roads, districts, services and the people who live there.
launcher-gpu = Graphics card
launcher-gpu-dedicated = Dedicated graphics · { $backend }
launcher-gpu-integrated = Integrated graphics · { $backend }
launcher-gpu-software = Software rendering · { $backend }
launcher-gpu-unknown = Not detected
launcher-graphics = Graphics
launcher-change = Change
launcher-whats-new = What's new
launcher-no-release = No release has been published yet: this copy was built from the source code.
launcher-release-notes = All release notes
launcher-update-banner = { $version } is out
launcher-update-banner-detail = You have { $current }. See what changed on the Updates page.
launcher-update-see = What's new
launcher-update-download = Download
launcher-update-install = Install update
launcher-update-downloading = Downloading { $version }…
launcher-update-progress = { $done } MB of { $total } MB
launcher-update-verifying = Checking the download…
launcher-update-installing = Installing…
launcher-update-done = { $version } is installed
launcher-update-done-detail = Restart the launcher to use it.
launcher-update-restart = RESTART
launcher-update-failed = The update failed: { $reason }. Nothing was changed.
launcher-update-manual = This folder cannot be updated from here: the release page is open in your browser.
launcher-update-busy = Close the game or wait for the test to end before updating.

## Graphics

launcher-graphics-title = Graphics
launcher-preset = Preset
launcher-suggested = Suggested for your graphics card: { $quality }
launcher-preset-details = What this preset draws
launcher-detail-shadows = Shadows
launcher-detail-shadows-off = Off
launcher-detail-shadows-on = { $cascades } cascades · { $range } m · { $size } px
launcher-detail-ao = Ambient occlusion
launcher-detail-bloom = Glow around lights
launcher-detail-smaa = Anti-aliasing (SMAA)
launcher-detail-trees = Tree detail
launcher-detail-buildings = Building detail up to
launcher-detail-meters = { $value } m
launcher-detail-vehicles = Vehicles on the roads
launcher-detail-pedestrians = People on the sidewalks
launcher-detail-up-to = up to { $value }
launcher-display = Display
launcher-world = World
launcher-sound = Sound

## Graphics test

launcher-test = Graphics test
launcher-test-hint = The game flies over the demonstration city for about a minute and measures how smoothly it draws.
launcher-test-this = Test { $quality }
launcher-test-best = Find the best preset
launcher-test-cancel = Stop the test
launcher-test-running = Testing { $quality }…
launcher-test-result = { $fps } frames per second · 95% of frames under { $p95 } ms
launcher-test-none = Not tested yet
launcher-test-found = Best preset for this computer: { $quality }
launcher-test-use = Use { $quality }
launcher-test-failed = The test did not finish.
launcher-verdict-smooth = Smooth
launcher-verdict-playable = Playable
launcher-verdict-heavy = Too heavy

## Updates

launcher-updates-title = Updates
launcher-installed = Installed
launcher-latest = Latest
launcher-platform = Platform
launcher-check-now = Check now
launcher-checking = Checking…
launcher-up-to-date = Up to date
launcher-check-failed = Could not reach GitHub: { $reason }
launcher-on-github = On GitHub
launcher-prerelease = Pre-release

## Settings

launcher-settings-title = Settings
launcher-section-launcher = Launcher
launcher-minimise-ready = Minimise when the game is ready
launcher-check-on-start = Check for updates on start
launcher-section-files = Game files
launcher-game-folder = Game folder
launcher-open-folder = Open folder
launcher-last-log = Last game log
launcher-last-log-hint = What the game wrote the last time it ran from here, useful if it closed unexpectedly.
launcher-open-log = Open log
launcher-section-about = About
launcher-about-launcher = Launcher
launcher-about-game = Game
launcher-about-graphics = Graphics

## Bottom bar

launcher-play = PLAY
launcher-playing = PLAYING
launcher-ready = Ready to build
launcher-ready-detail = { $version } · { $quality } graphics · last start took { $seconds } s
launcher-ready-first = { $version } · { $quality } graphics
launcher-played = Played { $time }
launcher-hours-minutes = { $hours } h { $minutes } min
launcher-minutes = { $minutes } min
launcher-stage-start = Starting the game…
launcher-stage-window = Opening the window…
launcher-stage-assets = Loading fonts and pictures…
launcher-stage-menu = The game is ready
launcher-stage-loading = Loading the city…
launcher-stage-game = Playing
launcher-game-missing = The game was not found next to the launcher ({ $path }).
launcher-game-failed = The game closed with an error (code { $code }). See the last game log.
launcher-game-start-failed = Could not start the game: { $reason }
