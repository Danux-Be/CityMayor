# Interface: window, HUD, tools, demo output.

window-title = CityMayor

## Headless demonstration (citymayor binary)

demo-map-info = Map { $width }×{ $height } tiles of { $tile } m · { $hz } Hz ticks · { $ticks } ticks per day
demo-budget-line = $ Month { $month } budget: +{ $income } / -{ $expenses } = { $net } → { $funds } $
demo-rejected = ! Action refused: { $reason }
demo-summary = Buildings: { $buildings } · road segments: { $segments } · average land value (zoned): { $value }
demo-calendar = Days elapsed: { $day } · month: { $month } · hour: { $hour }:00
demo-overlays-ready = Overlays available: { $list }
demo-overlays-planned = Overlays coming later: { $list }
demo-tile-sample = Sample tile { $tile }: zone { $zone } · land value { $value } · road access { $access }

## HUD

hud-population = Population
hud-funds = Funds
hud-date = Date
hud-date-value = Month { $month }, day { $day } · { $hour }:00
hud-weather = Weather
hud-weather-value = { $season } · { $temperature } °C
hud-weather-rain = { $season } · { $temperature } °C · rain
hud-weather-snow = { $season } · { $temperature } °C · snow
hud-demand = Demand
hud-demand-residential = R
hud-demand-commercial = C
hud-demand-industrial = I
hud-speed-pause = Pause
hud-speed-normal = Normal speed
hud-speed-fast = Fast
hud-speed-fastest = Very fast
hud-speed-label-pause = II
hud-speed-label-normal = 1×
hud-speed-label-fast = 2×
hud-speed-label-fastest = 3×
hud-help = Right-drag: rotate · Middle-drag: pan · Wheel: zoom · Space: pause · M: mute · Ctrl+Z: undo · Esc: cancel

## Tools

tool-roads = Roads
tool-roundabout = Roundabout
tool-zoning = Zoning
tool-bulldoze = Bulldoze
tool-land = Land
tool-paint = Paint
tool-dam = Dam
tool-power-line = Power line
tool-services = Services
tool-terrain = Terrain
terrain-raise = Raise
terrain-lower = Lower
terrain-level = Level
terrain-smooth = Smooth
terrain-slope = Slope
terrain-size = { $meters } m
terrain-strength-low = Gentle
terrain-strength-medium = Medium
terrain-strength-high = Strong
terrain-contours = Contour lines
terrain-undo = Undo
terrain-details = { $name } · { $altitude } m
terrain-cost = { $volume } m³ · { $cost }
terrain-grade = Grade { $grade }% (max { $max }%)
terrain-locked = Red areas are locked: buildings, their street, map edge.
tool-straight = Straight
tool-curved = Curved
tool-continuous = Continuous
tool-grid = Grid of streets
tool-parallel = Parallel
tool-replace = Replace
tool-raise = Raise
tool-lower = Lower
tool-road-height = Height { $meters } m
tool-roundabout-size = Ø { $meters } m
tool-roundabout-free = Free size
tool-roundabout-lanes = { $count ->
    [one] 1 lane
   *[other] { $count } lanes
}
tool-roundabout-details = Ø { $diameter } m · ring { $ring } m · { $lanes ->
    [one] 1 lane
   *[other] { $lanes } lanes
}
roundabout-island-lawn = Lawn
roundabout-island-flowers = Flower beds
roundabout-island-trees = Trees
roundabout-island-fountain = Fountain
roundabout-island-monument = Monument
roundabout-island-mountable = Mountable
tool-road-details = { $name } · { $length } m
tool-road-angle = { $angle }°
tool-snap-angle = Snap angles
tool-snap-length = Snap lengths
tool-snap-align = Line up
tool-snap-grid = Grid
tool-road-slope = slope { $slope } %
tool-road-cost = { $cost }

tool-hint-select = Choose a tool below.
tool-hint-road-start = Click to start the road.
tool-hint-road-end = Click to end the road. Hold Shift to place it freely. Right-click to stop.
tool-hint-curve-control = Click to set the bend of the curve.
tool-hint-road-continuous = Click to extend the road; it bends smoothly. Right-click to stop.
tool-hint-grid-start = Click a corner of the grid.
tool-hint-grid-side = Click to end the first side of the grid.
tool-hint-grid-depth = Click to set the depth of the grid.
tool-hint-parallel = Click beside a road to build a parallel road on that side.
tool-hint-replace = Click a road to change it to the selected type; its junctions and buildings stay. Ctrl+Z undoes it.
tool-grid-details = { $streets } streets · { $length } m
tool-error-grid-too-large = Too many streets: widen the spacing or draw a smaller grid.
tool-error-too-steep = Too steep: lengthen the ramp between these two heights.
tool-error-parallel-too-close = Too close to the road: widen the spacing.
tool-hint-roundabout = Click to place the roundabout: near a junction it centres on it and takes over the roads that cross it.
tool-hint-roundabout-center = Click the centre of the roundabout (it snaps to a nearby junction).
tool-hint-roundabout-size = Move to set the size, then click to build. Right-click to start again.
tool-hint-interchange = Click on a straight stretch of motorway to place the interchange.
tool-interchange-details = { $name } · { $length } m of road
tool-error-interchange-rules = Interchanges need a newer save: start a new city.
tool-hint-junction = Click on a junction to apply this setting.
tool-error-junction-rules = Junction settings need a newer save: start a new city.
tool-error-junction-none = Point at a junction where three roads or more meet.
tool-error-junction-same = This junction already has this setting.
tool-junction-details = Now: { $now }, crossings { $crossings } → { $next }, crossings { $next_crossings }
tool-junction-crossings-on = on
tool-junction-crossings-off = off
tool-junction-turns = Turn lanes { $lanes } → { $next_lanes } · Left turns { $left } → { $next_left }
tool-junction-left-allowed = allowed
tool-junction-left-banned = banned
tool-error-junction-turn-rules = Turn lanes and turn bans need a newer save: start a new city.
tool-error-interchange-no-highway = Point at a motorway.
tool-error-interchange-one-carriageway = This motorway needs its second carriageway, running the other way alongside.
tool-error-interchange-curve = The motorway bends here: pick a straight stretch.
tool-error-interchange-taken = Too close to another interchange.
tool-hint-zone-start = Click to place the first corner of the zone.
tool-hint-zone-next = Click to add a corner. Right-click removes the last one.
tool-hint-zone-close = Click the first corner, or double-click, to close the zone.
tool-hint-zone-brush = Hold and drag to paint the zone.
tool-zone-polygon = Polygon
zone-details = { $name }: { $area } m²
tool-hint-bulldoze = Click a road, or drag over buildings.

tool-hint-land = Click a blue parcel next to your city to buy it.
land-price = Price: { $price }
tool-hint-paint = Hold and drag to paint the ground. It is free and only changes the look.
paint-natural = Natural
paint-details = { $name }
tool-hint-service = Click near a road to place the building.
service-details = { $name } · { $width } × { $depth } m
    Cost: { $cost }
service-button = { $name } · { $cost }
tool-hint-dam-start = Click one bank of a river, high above the water.
tool-hint-dam-end = Click the opposite bank.
tool-hint-line-start = Click a power plant, a transformer station, a battery or the map edge.
tool-hint-line-end = Click where the next pylon goes; right-click to finish.
dam-details = Lake { $area } ha, +{ $rise } m
    Cost: { $cost }
    Floods −{ $cut } %
line-details = Power line { $length } m · { $cost }
    { $from } → { $to }
line-end-outside = outside connection
line-end-line = existing line
line-end-free = nothing (connect it to a plant, a transformer, a battery or the map edge)
tool-hint-terrain = Hold to shape the ground. Right-click to cancel.
tool-hint-level = Hold to bring the ground to the height where you started.
tool-hint-slope-start = Press where the slope starts, then drag.
tool-hint-slope-end = Release where the slope ends. Right-click to cancel.

tool-error-too-short = Too short.
tool-error-water = Roads can't cross water yet.

## Budget panel

hud-budget = Budget
budget-title = City budget
budget-funds = Funds
budget-this-month = This month (estimate)
budget-residential-tax = Residential taxes
budget-business-tax = Business taxes
budget-road-upkeep = Road upkeep
budget-building-upkeep = Building upkeep
budget-resources = Resource royalties
budget-snow = Snow clearing
budget-services = Utility upkeep
budget-education = Skilled workforce
budget-power-sales = Electricity sold
budget-power-purchases = Electricity bought
budget-works = Works and land
budget-net = Balance
budget-last-month = Last month
budget-tax-residential = Residential tax rate
budget-tax-business = Business tax rate
budget-tax-value = { $percent }%
budget-tax-hint = Higher taxes bring in more money but slow the city's growth.
money-signed = { $sign }${ $value }

## Info views

tool-info-views = Info views
overlay-off = Off
legend-low = Low
legend-high = High
info-resource = Resource
info-resource-value = { $name } { $percent }%
info-royalty = Monthly royalty
legend-flood-none = Dry
legend-flood-deep = Deep water
legend-power-off = No power
legend-power-on = Powered
legend-power-balance = Electricity: { $demand } MW needed, { $supply } MW produced
legend-water-dry = No water
legend-water-clean = Clean water
legend-water-balance = Water: { $demand } m³/day needed, { $supply } m³/day pumped ({ $polluted } polluted)
legend-sewage-off = Not drained
legend-sewage-on = Drained
legend-pollution-clean = Clean
legend-pollution-heavy = Heavily polluted
legend-noise-quiet = Quiet
legend-noise-loud = Loud
legend-sewage-balance = Sewage: { $capacity } m³/day capacity, { $untreated } m³/day dumped untreated
legend-garbage-collected = Collected
legend-garbage-piled = Piling up
legend-health-good = Healthy
legend-health-bad = Many sick
legend-health-balance = Health: { $sick } sick untreated, care for { $care } a day; { $deaths } deaths a day, { $waiting } waiting for a hearse
legend-crime-safe = Safe
legend-crime-unsafe = Unsafe
legend-crime-balance = Crime: { $crimes } a day; open cases: { $open }; police can handle { $capacity } a day
legend-fire-near = Fire station near
legend-fire-far = Far, or burning
legend-fire-balance = Fires: { $burning } burning, { $fires } today, { $destroyed } burned down; trucks out: { $out } of { $trucks }
legend-education-schooled = All in school
legend-education-missing = No school
legend-education-balance = Education: { $elementary } pupils for { $elementary_places } elementary places, { $high } for { $high_places } high school places; education level { $level }%
legend-garbage-balance = Garbage: { $produced } t/day produced, { $capacity } t/day collected at most, { $waiting } t waiting
legend-traffic-free = Free-flowing
legend-traffic-jammed = Congested
legend-traffic-modes = Rush hour: { $walkers } on foot · { $cyclists } by bike · { $vehicles } by car
legend-walk-few = Few on foot
legend-walk-many = 400+ an hour on foot
legend-served = Served by a road
legend-not-served = Not served
legend-zones = Residential · Commercial · Industrial
legend-empty = { "" }

## Info panel

info-building = Building
info-road = Road
info-type = Type
info-status = Status
info-capacity = Capacity
info-level = Level
info-residents = Residents
info-jobs = Jobs
info-land-value = Land value
info-length = Length
info-speed = Speed limit
info-condition = Condition
road-condition-good = good ({ $percent } % worn)
road-condition-cracked = cracked ({ $percent } % worn)
road-condition-damaged = damaged ({ $percent } % worn)
road-condition-slow = traffic { $percent } % slower
info-lanes = Lanes
info-lanes-value = { $forward } → · { $backward } ←
info-open = Open to traffic
info-percent = { $percent }%
info-upkeep = Upkeep
info-modules = Upgrades
module-add = Add { $module }
module-demolish = Demolish { $module }
module-gain-places = School places: { $before } → { $after }
module-gain-patients = Patients per day: { $before } → { $after }
module-gain-ambulances = Ambulances: { $before } → { $after }
module-gain-bodies = Deceased received per day: { $before } → { $after }
module-gain-jail = Holding places: { $before } → { $after }
module-gain-fire-trucks = Fire engines: { $before } → { $after }
module-gain-patrol-cars = Patrol cars: { $before } → { $after }
module-gain-cases = Cases handled per day: { $before } → { $after }
module-gain-garbage-trucks = Garbage trucks: { $before } → { $after }
module-gain-collection = Collection: { $before } → { $after } t per day
module-gain-water = Water output: { $before } → { $after } m³ per day
module-gain-sewage = Sewage treated: { $before } → { $after } m³ per day
module-gain-storage = Storage: { $before } → { $after } MWh
module-gain-battery-power = Power: { $before } → { $after } MW
module-gain-emission = Air pollution at the source: { $before } → { $after } %
module-gain-fleet = Vehicles housed: { $before } → { $after }
module-gain-repair = Road repaired: { $before } → { $after } m per day
conflict-road = This road crosses { $extensions }. Demolish it ({ $refund } refunded) and build the road?
conflict-extension = The { $module } needs the ground behind the { $service }: { $roads } road sections and { $buildings } buildings are in the way. Demolish them and build it?
conflict-confirm = Demolish and build
conflict-cancel = Cancel
module-gain-graves = Graves: { $before } → { $after }
module-gain-landfill = Landfill room: { $before } → { $after } t
module-gain-output = Peak output: { $before } → { $after } MW
module-gain-helicopters = Helicopters: { $before } → { $after }
module-cost = Costs { $cost }, upkeep +{ $upkeep } per month
module-refund = Demolishing refunds { $refund } ({ $percent } % of the { $paid } paid)
info-per-month = { $value } / month
info-powered = Powered
info-unpowered = No power
info-production = Production
info-power-value = { $now } of { $peak } MW
info-consumption = Consumption
info-kw = { $value } kW
info-mw = { $value } MW
info-throughput = Capacity
info-charge = Stored energy
info-mwh-value = { $stored } of { $capacity } MWh
info-water-output = Water pumped
info-water-value = { $now } of { $peak } m³/day
info-m3-day = { $value } m³/day
info-intake = Intake
info-sewage-capacity = Sewage treated
info-air-emission = Smoke
info-air-value = { $percent }% within { $meters } m
info-ground-emission = Soil
info-ground-value = +{ $percent }% a month
info-electricity = Electricity
info-water = Water
info-sewage = Sewage
info-pollution = Pollution exposure
info-health = Health
info-health-good = Healthy
info-health-sick = { $count } sick
info-health-mourning = { $count } deceased waiting
info-care = Nearest care
info-none = None in reach
info-ambulances = Ambulances
info-hearses = Hearses
info-health-service = Today
info-patients-value = { $now } of { $peak } patients/day
info-bodies-value = { $now } of { $peak } deceased/day
info-graves = Graves
info-graves-value = { $now } of { $peak }
info-safety = Safety
info-safety-safe = Safe
info-safety-cases = Open cases: { $count }
info-safety-unsafe = Unsafe (open cases: { $count })
info-patrol = Nearest police
info-patrol-cars = Patrol cars
info-cases-value = { $now } of { $peak } cases/day
info-cells = Holding cells
info-inmates = Inmates
info-fire = Fire
info-fire-response = Fire trucks within { $minutes } min
info-fire-none = No fire station in reach
info-fire-burning = On fire ({ $percent }% burned)
info-fire-fighting = Firefighters on site ({ $percent }% burned)
info-fire-trucks = Fire trucks
info-trucks-out-value = { $out } out of { $total }
info-fires-put-out = Fires put out today
info-pupils-elementary = Elementary pupils
info-pupils-high = High school students
info-pupils-higher = Higher education
info-pupils-enrolled = { $count } at { $school }
info-pupils-missing = { $missing } of { $count } without a school
info-students = Students
info-school-buses = School buses
info-garbage = Garbage
info-garbage-collected = Collected ({ $kg } kg waiting)
info-garbage-waiting = No truck comes ({ $kg } kg waiting)
info-garbage-piled = Piling up ({ $kg } kg)
info-trucks = Garbage trucks
info-garbage-collection = Collected
info-tonnes-value = { $now } of { $peak } t
info-tonnes-day-value = { $now } of { $peak } t/day
info-landfill = Landfill
info-yes = Connected
info-no = Missing
info-water-clean = Clean
info-water-polluted = Polluted
info-water-none = None
info-power-line = Power line
info-from = From
info-to = To
line-end-none = Nothing
hud-alerts = Alerts
alerts-title = Alerts
alerts-none = Nothing to report.
alerts-show = Show next
alert-residents = { $residents } residents · { $buildings } bldg.
alert-power-shortage = Power shortage
alert-water-shortage = Water shortage
alert-sewage-overflow = Untreated sewage
alert-landfill-full = Full landfills
alert-cemetery-full = Full cemeteries
alert-jails-full = Full jails
alert-deficit = Budget deficit
problem-no-power = No power
problem-no-water = No water
problem-polluted-water = Polluted water
problem-no-sewage = No sewage
problem-garbage = Garbage piling up
problem-sick = Many sick
problem-mourning = Deceased waiting
problem-crime = Unsafe
problem-burning = On fire
problem-no-school = No school
problem-pollution = Heavy pollution
info-hint = Click a building, a service, a road or a power line to see its details.

## Milestones

hud-milestone = Milestone
hud-milestone-value = { $number } · { $name }
progression-title = Milestones
progression-milestone = Reached
progression-xp = Expansion points
progression-xp-value = { $xp } / { $next }
progression-permits = Land permits used
progression-permits-value = { $used } of { $total }
progression-upcoming = Next milestones
progression-step = { $xp } XP · { $reward }
progression-next-unlocks = { $milestone } unlocks: { $unlocks }
progression-all-reached = Every milestone reached: the whole game is open.
progression-permits-only = more land permits
banner-milestone = Milestone reached: { $milestone }
banner-milestone-detail = Reward { $reward } · Unlocked: { $unlocks }

## Development tree

hud-development = Development
hud-development-value = { $points } points
development-title = Development tree
development-points = { $available } of { $earned } development points left
development-hint = Basic buildings come with their milestone. Spend points to unlock the others; some need the one before.
development-node = { $name } · { $points }
development-buy = Unlock { $name } for { $points } points.
development-done = { $name } is unlocked.
progression-points = Development points
progression-points-value = { $available } of { $earned }
banner-points = +{ $points } development points

# Public transport (rules 15 and later).
tool-transport = Transport
tool-bus-stop = Bus stop · { $cost }
tool-bus-line = New bus line
tool-lines = Lines
tool-hint-bus-stop = Click beside a street: buses stop on that side.
tool-hint-bus-line-start = Click the first stop of the line.
tool-hint-bus-line-next = Click the next stop.
tool-hint-bus-line-close = Click the next stop, or the first one again to open the line.
bus-stop-details = Bus stop · { $cost } · { $upkeep } / month
bus-line-details = New line · { $count ->
    [one] 1 stop
   *[other] { $count } stops
}
bus-line-close = Click to close the loop and open the line.
bus-line-picked = Already on this line.
budget-transit-fares = Bus fares
budget-transit-upkeep = Public transport upkeep
lines-title = Bus lines
lines-none = No line yet: place stops, then draw a line.
lines-riders = Riders at rush hour
lines-fleet = Buses running
lines-row = { $riders } / { $capacity } per hour · { $buses } buses
lines-previous = ‹ Previous
lines-next = Next ›
line-name = Line { $number }
unit-fare = ${ $value }
info-bus-stop = Bus stop
info-stop-lines = Lines
info-stop-boarding = Boarding at rush hour
info-stop-alighting = Alighting at rush hour
info-line-stops = Stops
info-line-buses = Buses
info-line-buses-value = { $running } running / { $wanted } asked
info-line-vehicle = Vehicles
line-vehicle-standard = Standard bus, { $seats } seats
line-vehicle-articulated = Articulated bus, { $seats } seats
info-line-frequency = Frequency
line-frequency-value = Every { $minutes } min
info-line-round = Round trip
unit-minutes = { $value } min
info-line-riders = Riders at rush hour
info-line-riders-value = { $riders } / { $capacity } per hour
info-line-refused = Left on the platform
info-line-monthly = Passengers per month
info-line-fare = Ticket price
info-line-fares = Fares per month
line-buses-less = − Bus
line-buses-more = + Bus
line-fare-less = − Fare
line-fare-more = + Fare
line-color = Colour
line-articulated = Articulated
line-delete = Delete line
legend-transit-none = Not served
legend-transit-served = Stop nearby
legend-transit-balance = Buses: { $riders } riders at rush hour · { $lines } lines · { $buses } buses
alert-lines-down = Bus lines stopped
alert-lines-full = Full buses
alert-refused-value = { $riders } / hour left behind
stop-in-service = In service
stop-no-line = No line yet

# Taxis and coaches (rules 16 and later).
tool-taxi-stand = Taxi stand · { $cost }
tool-hint-taxi-stand = Click beside a street: taxis wait on that side.
taxi-stand-details = Taxi stand · { $cost } · { $upkeep } / month
info-taxi-stand = Taxi stand
info-stand-boarding = Taxi rides at rush hour
budget-taxi-fares = Taxi fares
budget-coach-fares = Coach tickets
lines-taxis = Taxis
lines-taxis-row = { $rides } rides / hour · { $busy } / { $fleet } taxis busy
lines-taxis-none = No taxi: build a taxi depot
lines-coaches = Coaches
lines-coaches-row = { $travellers } travellers / day · { $stations } stations
info-taxi-fleet = Taxis
info-taxi-fleet-value = { $busy } busy / { $fleet } in the fleet
info-taxi-rides = Rides at rush hour
info-taxi-refused = Refused for lack of taxis
info-taxi-fare = Fare
taxi-fare-value = { $base } + { $km } / km
info-taxi-dispatch = Pick-up
taxi-dispatch-on = Anywhere within { $km } km (dispatch)
taxi-dispatch-off = At taxi stands only
info-coach-route = Route to the outside
info-coach-departures = Departures
coach-departures-value = { $departures ->
    [0] None
    [one] 1 per hour
   *[other] { $departures } per hour
}
info-coach-coaches = Coaches in service
info-coach-seats = Seats per day
info-coach-outbound = Residents leaving per day
info-coach-visitors = Visitors per day
info-coach-fare = Ticket price
taxi-fare-less = − Fare / km
taxi-fare-more = + Fare / km
coach-departures-less = − Departure
coach-departures-more = + Departure
coach-fare-less = − Ticket
coach-fare-more = + Ticket
alert-taxis-short = Not enough taxis
alert-taxis-value = { $riders } / hour refused
alert-coaches-no-exit = Coaches without a way out

# Tram (rules 17)
tool-tram-tracks = Tram tracks
tool-hint-tram-tracks = Click a street, avenue or boulevard to lay tram tracks; click tracks to remove them.
tram-tracks-details = Lay tram tracks · { $cost }
tram-tracks-remove = Remove these tram tracks
tool-tram-stop = Tram stop · { $cost }
tool-hint-tram-stop = Click beside a street with tram tracks: trams stop on that side.
tram-stop-details = Tram stop · { $cost } · { $upkeep } / month
info-tram-stop = Tram stop
lines-row-tram = { $riders } / { $capacity } per hour · { $buses } trams
lines-trams = Trams
lines-trams-row = { $running } / { $fleet } trams running · { $km } km of track
info-line-trams = Trams
line-vehicle-tram = Three-car tram, { $seats } places
info-tram-fleet = Trams
info-tram-fleet-value = { $running } running / { $fleet } in the depots
info-tram-tracks = Tram tracks

# Railways (rules 18 and later).
tool-rail = Railway
tool-rail-viaduct = Viaduct
tool-hint-rail-start = Click where the railway starts: a track end, the map edge or open land.
tool-hint-rail-end = Click where the track ends; it carries on from there. Right-click to stop.
rail-details = { $elevated ->
    [yes] Viaduct
   *[other] Railway
} · { $length } m · { $cost }
rail-crossings = { $count ->
    [one] 1 level crossing
   *[other] { $count } level crossings
}
rail-remove = Remove this railway
budget-train-fares = Train tickets
lines-trains = Trains
lines-trains-row = { $running } / { $fleet } trains running · { $km } km of track
lines-intercity = Intercity trains
lines-intercity-row = { $travellers } travellers / day · { $stations } stations
lines-row-train = { $riders } / { $capacity } per hour · { $buses } trains
info-line-trains = Trains
line-vehicle-train = Four-car train, { $seats } seats
info-train-stop = Station platforms
info-train-fleet = Trains
info-train-fleet-value = { $running } running / { $fleet } at the stations
info-rail-tracks = Railway

# Metro (rules 19 and later).
tool-metro-tunnel = Metro tunnel
tool-metro-ground = Metro track
tool-metro-viaduct = Metro viaduct
tool-hint-metro-start = Click where the metro track starts: a track end (any level) or open land.
tool-hint-metro-end = Click where the track ends; it carries on from there. Two levels meeting make a ramp. Right-click to stop.
metro-details = { $level ->
    [tunnel] Tunnel
    [viaduct] Viaduct
   *[other] Surface track
} · { $length } m · { $cost }
metro-remove = Remove this metro track
underground-view = Underground view
lines-metros = Metro
lines-metros-row = { $running } / { $fleet } trains running · { $km } km of tunnel
lines-row-metro = { $riders } / { $capacity } per hour · { $buses } trains
info-line-metros = Metro trains
line-vehicle-metro = Four-car metro train, { $seats } seats
info-metro-stop = Underground platforms
info-metro-fleet = Metro trains
info-metro-tracks = Metro
info-intercity = Intercity service
info-intercity-route = To the map edge
info-intercity-trains = Intercity trains
info-intercity-seats = Seats per day
info-intercity-departures = Departures
intercity-departures-value = { $departures } per hour
info-intercity-outbound = Leaving per day
info-intercity-visitors = Visitors per day
info-intercity-fare = Ticket
tool-ferry-pier = Ferry pier ({ $cost })
tool-hint-ferry-pier = Click on a shore beside deep water: ferries berth along the pontoon.
ferry-pier-details = Ferry pier · { $cost } · { $upkeep } / month
budget-ferry-fares = Ferry and ship tickets
budget-marina-income = Marina berths
budget-air-fares = Plane tickets
budget-freight-fees = Freight handling
lines-ferries = Ferries
lines-ferries-row = { $running } / { $fleet } ferries running · { $quays } quays
lines-ships = Ships
lines-ships-row = { $travellers } travellers / day · { $ports ->
    [one] 1 port
   *[other] { $ports } ports
}
lines-row-ferry = { $riders } / { $capacity } per hour · { $buses } ferries
info-line-ferries = Ferries
line-vehicle-ferry = Passenger ferry, { $seats } seats
info-ferry-pier = Ferry pier
info-port-quay = Port quay
info-ferry-fleet = Ferries
info-ships = Ships to the outside
info-ship-route = To the map edge
info-ship-ships = Ships
info-ship-seats = Seats per day
info-ship-departures = Departures
ship-departures-value = { $departures } per hour
info-ship-outbound = Leaving per day
info-ship-visitors = Visitors per day
info-ship-fare = Ticket
info-marina-berths = Berths
info-marina-visitors = Visitors per day
info-marina-rent = Berth rents
info-marina-value = Land value
marina-value-value = Higher within { $reach } m
info-runways = Runways
info-flights = Flights to the outside
info-planes = Planes
info-flight-seats = Seats per day
info-flight-departures = Departures
flight-departures-value = { $departures } per hour
info-flight-outbound = Leaving per day
info-flight-visitors = Visitors per day
info-flight-fare = Ticket
info-approach = Approach zones
approach-value = Low buildings up to { $low } m from the runway ends, mid-rise up to { $length } m
info-freight = Freight to the outside
info-freight-trips = Trips
freight-trips-value = { $trips } per day
info-freight-capacity = Capacity
info-freight-carried = Carried
tonnes-value = { $tonnes } t per day
info-freight-fees = Handling fees
info-goods-production = City production
info-goods-consumption = City consumption
info-goods-exports = Exports
info-goods-imports = Imports
info-goods-trucks = Trucks to the outside
trucks-value = { $trucks } per day
info-goods-stuck = Stuck goods
progress-title = City progress
progress-current = Milestone { $number } · { $name }
progress-milestones = Milestones
progress-milestone-number = Milestone { $number }
progress-reached = Reached: everything below is yours.
progress-requires = { $xp } of { $next } expansion points
progress-reward = { $reward } reward
progress-points = +{ $points } development points
progress-permits = { $permits } land permits
progress-unlocks = Unlocks
progress-column = M{ $number }
budget-balance = Income { $income } · Expenses { $expenses }
info-of = of
