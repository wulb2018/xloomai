//! 让宿主面板随可用服务变化。运行前用 runtime/rebuild-r1.ps1 生成参考镜像。
use std::path::Path;
use std::task::Poll;
use std::time::Duration;
use x_runtime::{Access, Event, Field, Plan, Runtime};

fn main() -> Result<(), String> {
    let images = Path::new("target/r1-regression/target/debug");
    let rt = Runtime::new()?;
    let level = Field::new("panel.level", Access::Layered, [0]);
    let panel = Plan::default()
        .write(level.clone())
        .on_weave(|cx| cx.write("panel.level", &[1]))
        .during(&["counter"], |cx| cx.write("panel.level", &[2]))
        .during_steps(&["counter", "gate"], || {
            let mut started = false;
            move |cx, waker| {
                if !started {
                    started = true;
                    let ready = waker.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(20));
                        ready.wake();
                    });
                    return Poll::Pending;
                }
                Poll::Ready(cx.write("panel.level", &[3]))
            }
        });
    let show = || {
        for event in rt.take_events() {
            match event {
                Event::During { path, entered, .. } => {
                    println!(
                        "{} {}",
                        if entered { "enter" } else { "leave" },
                        path.join(" / ")
                    );
                }
                Event::Drift { field, .. } => println!("kept the outside setting {field}"),
                _ => {}
            }
        }
        println!("panel level {}", level.read()[0]);
    };

    rt.weave_with(&images.join("canvas.xs"), &panel)?;
    show();
    let counter = rt.weave(&images.join("counter_v1.xs"))?;
    show();
    rt.weave(&images.join("gate.xs"))?;
    show();

    // 面板挂起期间，另一根线仍可登记公告。发布时再读取最终等级。
    rt.execute(counter, |effects| {
        let current = level.clone();
        effects.after_quiet(move || {
            println!("published panel level {}", current.read()[0]);
            || println!("removed the notice")
        });
        Ok::<_, String>(())
    })
    .map_err(|e| format!("the panel is not available: {e:?}"))??;
    if !rt.run_until(Duration::from_secs(2), |rt| !rt.has_pending()) {
        return Err("timed out waiting for the panel".into());
    }
    show();

    rt.unweave(counter);
    show();
    level.external_write(&[4])?;
    rt.unweave_all();
    show();
    Ok(())
}
