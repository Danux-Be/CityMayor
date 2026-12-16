# Road types, road works and roundabouts.

road-gravel = Gravel road
road-street = Two-lane street
road-one-way-single = One-way street (1 lane)
road-one-way = One-way street (2 lanes)
road-avenue = Four-lane avenue
road-alley = Alley
road-street-trees = Tree-lined street
road-street-parking = Street with parking
road-street-bike = Street with bike lanes
road-street-wide-walk = Shopping street (wide sidewalks)
road-avenue-2-1 = Three-lane avenue (2 + 1)
road-avenue-trees = Tree-lined avenue with parking
road-avenue-bus = Avenue with bus lanes
road-avenue-bike = Avenue with bike lanes
road-boulevard-bus = Boulevard with bus and bike lanes
road-highway-noise = Highway with noise barriers
road-highway-one-way-noise = Highway carriageway with noise barriers
road-family-streets = Streets
road-family-avenues = Avenues
road-family-boulevards = Boulevards
road-family-highways = Highways
interchange-cloverleaf = Cloverleaf interchange
interchange-diamond = Diamond interchange
interchange-parclo = Half-cloverleaf interchange
road-boulevard = Boulevard with median
road-boulevard-wide = Six-lane boulevard
road-highway = Highway
road-highway-one-way = Highway carriageway (one-way, 3 lanes)
road-highway-ramp = Highway ramp
road-custom = Custom road
road-roundabout = Roundabout

road-speed-limit = { $speed } km/h
road-under-construction = Under construction ({ $percent }%)
road-opens-in = Opens in { $days ->
    [one] 1 day
   *[other] { $days } days
}

event-roundabout-built = Roundabout built
event-road-replaced = Road changed to { $road }
event-roads-removed = { $count ->
    [one] Road demolished
   *[other] { $count } road sections demolished
}
event-roads-opened = { $count ->
    [one] A road has opened to traffic
   *[other] { $count } roads have opened to traffic
}
junction-auto = Automatic junction
junction-lights = Traffic lights
junction-all-stop = All-way stop
junction-priority = Priority road
junction-crossings = Pedestrian crossings
junction-turn-lanes = Turn lanes
junction-no-left = No left turn
