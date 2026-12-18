# Names of simulation concepts: zones, buildings, overlays, statistics, events.

## Zones

zone-unzoned = Unzoned
zone-residential = Residential
zone-commercial = Commercial
zone-industrial = Industrial

## Building types

building-kind-household = Housing
building-kind-shop = Shop
building-kind-factory = Factory

## Overlays

overlay-zone = Zoning
overlay-land-value = Land value
overlay-road-access = Road access
overlay-population = Population density
overlay-traffic = Traffic
overlay-pedestrians = Pedestrians
overlay-noise = Noise
overlay-ground-pollution = Ground pollution
overlay-pollution = Air pollution
overlay-service-coverage = Service coverage
overlay-electricity = Electricity
overlay-water = Water
overlay-sewage = Sewage
overlay-garbage = Garbage
overlay-health = Health
overlay-crime = Crime
overlay-fire = Fire
overlay-education = Education
surface-meadow = Meadow
surface-dry-grass = Dry grass
surface-forest-floor = Forest floor
surface-rock = Rock
surface-sand = Sand
surface-soil = Soil
surface-gravel = Gravel
resource-fertile = Fertile land
resource-ore = Ore
resource-oil = Oil
resource-groundwater = Groundwater
season-spring = Spring
season-summer = Summer
season-autumn = Autumn
season-winter = Winter
event-season = { $season } begins
overlay-flood-risk = Flood risk

## City statistics

stat-tick = Tick
stat-population = Population
stat-housing-capacity = Housing
stat-jobs = Jobs
stat-unemployed = Unemployed
stat-happiness = Happiness
stat-demand-residential = Res. demand
stat-demand-commercial = Com. demand
stat-demand-industrial = Ind. demand
stat-funds = Funds
stat-buildings = Buildings
stat-road-segments = Road segments
stat-average-land-value = Average land value

## Events

event-zone-applied = { $changed ->
    [one] 1 tile zoned as { $zone }
   *[other] { $changed } tiles zoned as { $zone }
}
event-zone-shape = { $area } m² zoned as { $zone }
event-bulldozed = { $removed ->
    [one] 1 building demolished
   *[other] { $removed } buildings demolished
}
event-road-built = Road built ({ $length } m)
event-building-built = Construction started: { $kind } ({ $capacity } capacity)
event-building-completed = { $kind } completed

## Construction stages

construction-site-preparation = Site preparation
construction-foundations = Foundations
construction-structure = Structural work
construction-finishing = Finishing works
construction-raising = Raising works
construction-complete = Completed
construction-progress = { $stage } ({ $percent }%)
event-household-emptied = A home was abandoned
event-land-bought = New land bought ({ $cost })
event-flood-announced = Flood warning: rivers will rise about { $rise } m tomorrow
event-flood-started = Rivers are rising
event-flood-ended = Rivers are back to normal
event-flood-damage = Flood: { $buildings } buildings hit, { $people } people evacuated, cleanup { $cost }
event-dam-built = Dam built ({ $cost })
event-dam-removed = Dam removed
event-power-line-built = Power line built ({ $cost })
event-power-line-removed = Power line removed
event-service-built = { $name } built ({ $cost })
event-milestone-reached = Milestone { $number } reached: { $name }! Reward: { $reward }
event-service-developed = { $name } unlocked ({ $points } development points)
event-service-removed = { $name } demolished
event-module-built = { $module } added to { $name } ({ $cost })
event-module-removed = { $module } of { $name } demolished, { $refund } refunded
module-classroom-wing = Classroom wing
module-teaching-building = Teaching building
module-consultation-wing = Consultation wing
module-ward-wing = Ward wing
module-ambulance-garage = Ambulance garage
module-cremation-furnace = Extra furnace
module-fire-bay = Fire engine bay
module-patrol-garage = Patrol car garage
module-cell-block = Cell block
module-garbage-garage = Garbage truck garage
module-extra-pump = Extra pump
module-settling-basin = Settling basin
module-second-tank = Second tank
module-container-row = Container row
module-filters = Flue gas filters
module-depot-hall = Extra depot hall
module-machine-garage = Road machinery garage
module-new-section = New burial section
module-new-cell = New landfill cell
module-extra-field = Extra solar field
module-detention-wing = Detention wing
module-helipad = Helipad
event-terrain-changed = Ground reshaped ({ $cost })
event-undone = Undone, { $refund } refunded
event-budget-settled = Budget for month { $month }: +${ $income } / -${ $expenses } → ${ $funds }

## Service buildings

service-group-education = Education
service-group-health = Health & deathcare
service-group-fire = Fire & rescue
service-group-police = Police
service-group-administration = Administration
service-group-communications = Communications
service-group-electricity = Electricity
service-group-water = Water & sewage
service-group-garbage = Garbage
service-group-transport = Transport
service-group-roads = Parking & roads
service-group-parks = Parks & recreation

service-elementary-school = Elementary school
service-high-school = High school
service-college = College
service-university = University
service-medical-clinic = Medical clinic
service-hospital = Hospital
service-cemetery = Cemetery
service-crematorium = Crematorium
service-fire-house = Fire house
service-fire-station = Fire station
service-fire-helicopter-depot = Firefighting helicopter depot
service-firewatch-tower = Firewatch tower
service-emergency-shelter = Emergency shelter
service-police-station = Police station
service-police-headquarters = Police headquarters
service-prison = Prison
service-city-hall = City hall
service-welfare-office = Welfare office
service-central-bank = Central bank
service-post-office = Post office
service-post-sorting = Post sorting facility
service-telecom-tower = Telecom tower
service-radio-mast = Radio mast
service-small-coal-plant = Small coal power plant
service-coal-plant = Coal power plant
service-gas-plant = Gas power plant
service-nuclear-plant = Nuclear power plant
service-geothermal-plant = Geothermal power plant
service-solar-station = Solar power station
service-wind-turbine = Wind turbine
service-transformer-station = Transformer station
service-battery-storage = Battery storage
service-water-tower = Water tower
service-groundwater-pump = Groundwater pump
service-water-pumping-station = Water pumping station
service-wastewater-plant = Wastewater treatment plant
service-sewage-outlet = Sewage outlet
service-landfill = Landfill
service-incineration-plant = Incineration plant
service-recycling-center = Recycling center
service-bus-depot = Bus depot
service-bus-station = Bus station
service-taxi-depot = Taxi depot
service-tram-depot = Tram depot
service-subway-station = Subway station
service-train-station = Train station
service-ferry-port = Passenger port
service-marina = Marina
service-airfield = Airfield
service-regional-airport = Regional airport
service-international-airport = International airport
service-cargo-station = Cargo station
service-cargo-port = Cargo port
service-air-cargo-terminal = Air cargo terminal
service-parking-hall = Parking hall
service-automated-parking = Automated parking
service-road-maintenance = Road maintenance depot
service-park-maintenance = Park maintenance depot
service-small-park = Small park
service-city-park = City park
service-playground = Playground
service-dog-park = Dog park
service-skate-park = Skate park
service-sports-park = Sports park

## Milestones (progression)

milestone-0 = Founding
milestone-1 = Hamlet
milestone-2 = Small Village
milestone-3 = Village
milestone-4 = Large Village
milestone-5 = Market Town
milestone-6 = Small Town
milestone-7 = Town
milestone-8 = Growing Town
milestone-9 = Large Town
milestone-10 = County Town
milestone-11 = Small City
milestone-12 = City
milestone-13 = Large City
milestone-14 = Regional Capital
milestone-15 = Major City
milestone-16 = Metropolis
milestone-17 = Large Metropolis
milestone-18 = Global City
milestone-19 = Megacity
milestone-20 = Megalopolis

feature-land = Land purchase
feature-taxes = Tax rates
feature-roundabouts = Roundabouts
feature-power-lines = Power lines
feature-dams = Dams
feature-bus-lines = Bus stops and lines
upgrade-articulated-buses = Articulated buses
feature-taxi-stands = Taxi stands
feature-coach-lines = Intercity coaches
upgrade-taxi-dispatch = Taxi dispatch: pick-up anywhere
feature-tram-lines = Trams: tracks, stops and lines
feature-railways = Railways: tracks, stations and trains
feature-metro = Metro: tunnels, subway stations and trains
feature-ferries = Water transport: ports, piers, ferries and ships
feature-flights = Air travel: airfields, airports and flights to the outside
feature-freight = Freight: cargo stations, cargo ports and air cargo terminals

overlay-transit = Public transport

line-state-running = Running
line-state-no-buses = No bus available: build a bus depot
line-state-no-trams = No tram available: build a tram depot
line-state-stop-off-road = A stop has lost its street
line-state-unreachable = No route between two stops
coach-state-running = Running
coach-state-off = No departure
coach-state-no-road = The station has lost its street
coach-state-no-exit = No road to the outside: link it to a highway or the map edge
intercity-state-running = Running
intercity-state-off = No departure
intercity-state-no-exit = No track to the outside: lay a railway to the map edge
line-state-no-trains = No train: a station brings 4 trains
seaway-state-running = Running
seaway-state-off = No departure
seaway-state-no-exit = No waterway to the outside: the river or lake must reach the map edge, and no railway bridge may cross it
airway-state-running = Running
airway-state-off = No departure
approach-cap-low = Approach zone: low buildings only
approach-cap-mid = Approach zone: mid-rise buildings at most
freight-state-running = Running
freight-state-off = No trip
freight-state-no-exit = No route to the outside
freight-state-no-airport = No regional or international airport
line-state-no-ferries = No ferry: a passenger port brings 4 ferries

event-upgrade-developed = { $name } unlocked ({ $points } development points)
event-bus-stop-built = Bus stop built ({ $cost })
event-bus-stop-removed = { $lines ->
    [0] Bus stop removed
    [one] Bus stop removed, with the line left with a single stop
   *[other] Bus stop removed, with { $lines } lines left with a single stop
}
event-line-created = New bus line opened
event-line-changed = Bus line updated
event-line-removed = Bus line removed
event-taxi-stand-built = Taxi stand built ({ $cost })
event-taxi-fare-changed = Taxi fare set to { $fare } / km
event-coaches-changed = Coach timetable updated
event-tram-tracks-laid = Tram tracks laid ({ $cost })
event-tram-tracks-removed = Tram tracks removed
event-tram-stop-built = Tram stop built ({ $cost })
event-rail-built = { $elevated ->
    [yes] Viaduct built: { $length } m ({ $cost })
   *[other] Railway laid: { $length } m ({ $cost })
}
event-rail-cleared = { $count ->
    [one] 1 building made way for the railway
   *[other] { $count } buildings made way for the railway
}
event-rail-removed = Railway removed ({ $length } m)
event-trains-changed = Intercity train timetable updated
event-metro-built = { $level ->
    [tunnel] Metro tunnel dug: { $length } m ({ $cost })
    [viaduct] Metro viaduct built: { $length } m ({ $cost })
   *[other] Metro track laid: { $length } m ({ $cost })
}
event-metro-removed = Metro track removed ({ $length } m)
line-state-no-metros = No metro train: a subway station brings 3 trains
event-ferry-pier-built = Ferry pier built ({ $cost })
event-ships-changed = Ship timetable updated
