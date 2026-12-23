use std.math

const days: F64 = 365.24

/// 太阳系里的一个天体。
record Body {
    x: F64
    y: F64
    z: F64
    vx: F64
    vy: F64
    vz: F64
    mass: F64
}

fn planet(x: F64, y: F64, z: F64, vx: F64, vy: F64, vz: F64, mass: F64) -> Body {
    const solar = 4.0 * math.pi * math.pi
    return Body {
        x: x,
        y: y,
        z: z,
        vx: vx * days,
        vy: vy * days,
        vz: vz * days,
        mass: mass * solar,
    }
}

fn system() -> List[Body] {
    var bodies: List[Body] = []
    bodies.push(planet(x: 0.0, y: 0.0, z: 0.0, vx: 0.0, vy: 0.0, vz: 0.0, mass: 1.0))
    bodies.push(
        planet(
            x: 4.84143144246472090e+00,
            y: -1.16032004402742839e+00,
            z: -1.03622044471123109e-01,
            vx: 1.66007664274403694e-03,
            vy: 7.69901118419740425e-03,
            vz: -6.90460016972063023e-05,
            mass: 9.54791938424326609e-04,
        ),
    )
    bodies.push(
        planet(
            x: 8.34336671824457987e+00,
            y: 4.12479856412430479e+00,
            z: -4.03523417114321381e-01,
            vx: -2.76742510726862411e-03,
            vy: 4.99852801234917238e-03,
            vz: 2.30417297573763929e-05,
            mass: 2.85885980666130812e-04,
        ),
    )
    bodies.push(
        planet(
            x: 1.28943695621391310e+01,
            y: -1.51111514016986312e+01,
            z: -2.23307578892655734e-01,
            vx: 2.96460137564761618e-03,
            vy: 2.37847173959480950e-03,
            vz: -2.96589568540237556e-05,
            mass: 4.36624404335156298e-05,
        ),
    )
    bodies.push(
        planet(
            x: 1.53796971148509165e+01,
            y: -2.59193146099879641e+01,
            z: 1.79258772950371181e-01,
            vx: 2.68067772490389322e-03,
            vy: 1.62824170038242295e-03,
            vz: -9.51592254519715870e-05,
            mass: 5.15138902046611451e-05,
        ),
    )
    var px = 0.0
    var py = 0.0
    var pz = 0.0
    for b in bodies {
        set px = px + (b.vx * b.mass)
        set py = py + (b.vy * b.mass)
        set pz = pz + (b.vz * b.mass)
    }
    const solar = bodies[0].mass
    set bodies[0].vx = -px / solar
    set bodies[0].vy = -py / solar
    set bodies[0].vz = -pz / solar
    return bodies
}

fn energy(bodies: List[Body]) -> F64 {
    var e = 0.0
    for i in 0..bodies.len() {
        const a = bodies[i]
        set e = e + (0.5 * a.mass * ((a.vx * a.vx) + (a.vy * a.vy) + (a.vz * a.vz)))
        for j in (i + 1)..bodies.len() {
            const b = bodies[j]
            const dx = a.x - b.x
            const dy = a.y - b.y
            const dz = a.z - b.z
            set e = e - ((a.mass * b.mass) / math.sqrt((dx * dx) + (dy * dy) + (dz * dz)))
        }
    }
    return e
}

/// 小数运算：五个天体互相吸引。
strand Bench @1 {
    /// 返回开始和结束时的能量，各 9 位小数。
    /// n: 走几步
    tool run(n: I64) -> String {
        var bodies = system()
        const start = energy(bodies)
        const dt = 0.01
        for step in 0..n {
            for i in 0..bodies.len() {
                for j in (i + 1)..bodies.len() {
                    const dx = bodies[i].x - bodies[j].x
                    const dy = bodies[i].y - bodies[j].y
                    const dz = bodies[i].z - bodies[j].z
                    const d2 = (dx * dx) + (dy * dy) + (dz * dz)
                    const mag = dt / (d2 * math.sqrt(d2))
                    const mi = bodies[i].mass * mag
                    const mj = bodies[j].mass * mag
                    set bodies[i].vx = bodies[i].vx - (dx * mj)
                    set bodies[i].vy = bodies[i].vy - (dy * mj)
                    set bodies[i].vz = bodies[i].vz - (dz * mj)
                    set bodies[j].vx = bodies[j].vx + (dx * mi)
                    set bodies[j].vy = bodies[j].vy + (dy * mi)
                    set bodies[j].vz = bodies[j].vz + (dz * mi)
                }
            }
            for i in 0..bodies.len() {
                set bodies[i].x = bodies[i].x + (dt * bodies[i].vx)
                set bodies[i].y = bodies[i].y + (dt * bodies[i].vy)
                set bodies[i].z = bodies[i].z + (dt * bodies[i].vz)
            }
        }
        const end = energy(bodies)
        return "\{math.round_to(x: start, digits: 9)} \{math.round_to(x: end, digits: 9)}"
    }
}
