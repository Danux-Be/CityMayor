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
overlay-noise = Noise
overlay-pollution = Pollution
overlay-service-coverage = Service coverage
overlay-electricity = Electricity
overlay-water = Water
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
event-terrain-changed = Ground reshaped ({ $cost })
event-undone = Undone, { $refund } refunded
event-budget-settled = Budget for month { $month }: +${ $income } / -${ $expenses } → ${ $funds }
