// Ironfront V1.0 官方全沙盒示范脚本 (Rhai Sandbox)
// 演示：开局初始化、周期计时器、自定义 UI 实时更新、定点战术空袭、紧急空投增援、击杀赏金！

fn on_match_start(api) {
    api.set_var("supply_prog", 0.0);
    api.set_var("kills_p0", 0.0);
    api.set_timer("supply_tick", 1.0, true);
    api.ui_set_text("tactical_support", "supply_status", "卫星在线 | 击杀数: 0 | 每20秒 +1 CP");
    api.ui_set_progress("tactical_support", "charge_bar", 0.0);
    api.ui_show_toast("🎖 战术支援 Mod 已启动：顶部面板可呼叫空袭与装甲空投！", 5.0);
}

fn on_timer(api, timer_id) {
    if timer_id == "supply_tick" {
        let p = api.get_var("supply_prog") + 0.05;
        if p >= 1.0 {
            api.set_var("supply_prog", 0.0);
            api.add_resource(0, "command_pts", 1.0);
            api.add_resource(1, "command_pts", 1.0);
            api.ui_set_progress("tactical_support", "charge_bar", 0.0);
            api.ui_show_toast("🎖 指挥部补给抵达：+1 战术点 (CP)", 3.0);
        } else {
            api.set_var("supply_prog", p);
            api.ui_set_progress("tactical_support", "charge_bar", p);
        }
    }
}

fn on_unit_killed(api, victim_def, victim_fac, killer_fac, x, y) {
    if killer_fac == 0 && victim_fac != 0 {
        let k = api.get_var("kills_p0") + 1.0;
        api.set_var("kills_p0", k);
        api.add_resource(0, "credits", 15.0);
        let k_int = k.to_int();
        api.ui_set_text("tactical_support", "supply_status", "卫星在线 | 击杀赏金 +$15 | 击杀: " + k_int);
    }
}

fn on_ability_cast(api, faction, ability_id, x, y) {
    if faction == 0 && ability_id == "tank_overdrive" {
        api.ui_show_toast("⚡ 主战坦克引擎超频启动 (6s)!", 2.5);
    }
}

fn on_ui_action(api, faction, panel_id, action_id, x, y) {
    if panel_id != "tactical_support" {
        return;
    }

    if action_id == "call_airstrike" {
        if api.get_resource(faction, "credits") < 450.0 || api.get_resource(faction, "command_pts") < 1.0 {
            api.ui_show_toast("❌ 资金不足 ($450) 或战术点不足 (1 CP)!", 3.0);
            return;
        }
        api.spend_resource(faction, "credits", 450.0);
        api.spend_resource(faction, "command_pts", 1.0);

        // 在标定点周围落下 5 枚高爆饱和重磅航弹！
        for i in 0..5 {
            let ox = api.rand_range(-62.0, 62.0);
            let oy = api.rand_range(-62.0, 62.0);
            let bx = x + ox;
            let by = y + oy;
            api.deal_area_damage(faction, bx, by, 72.0, 220.0, 26.0);
            api.spawn_explosion(bx, by, 44.0);
        }
        api.push_alert(faction, "✈ 饱和战术空袭已命中目标区!", x, y);
        api.ui_show_toast("✈ 饱和战术空袭打击完成!", 3.5);
    } else if action_id == "call_tank_drop" {
        if api.get_resource(faction, "credits") < 650.0 || api.get_resource(faction, "command_pts") < 1.0 {
            api.ui_show_toast("❌ 资金不足 ($650) 或战术点不足 (1 CP)!", 3.0);
            return;
        }
        api.spend_resource(faction, "credits", 650.0);
        api.spend_resource(faction, "command_pts", 1.0);

        let sx = api.spawn_x(faction);
        let sy = api.spawn_y(faction);
        api.spawn_unit("main_battle_tank", faction, sx + 55.0, sy + 20.0);
        api.spawn_unit("main_battle_tank", faction, sx + 55.0, sy - 20.0);
        api.push_alert(faction, "📦 2 辆增援主战坦克已空投至基地!", sx, sy);
        api.ui_show_toast("📦 装甲增援排已空投着陆!", 3.5);
    }
}
