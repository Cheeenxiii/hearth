# Machines with a 64-bit ARM processor

Written by `cargo xtask machines` from the kernel of the image ([ADR 0059](adr/0059-arm-machines-from-device-trees.md)). The numbers count device trees: a machine may have several, one for each version of its board.

513 machines have storage, a USB port, a screen or an output for one, and a GPU with OpenGL ES 3. The image has the drivers of all four for 312 of them. **None is known to work until someone tries it**, and each needs firmware that starts UEFI programs from a USB drive, its own or one that Hearth provides. The Anbernic handhelds with an Allwinner H700 are not here: they have an image of their own, with another kernel, and none has been tried either ([ADR 0069](adr/0069-a-family-with-a-kernel-of-its-own.md), [first try](first-try-h700.md)).

## Expected to start

| Processor | Machines |
|---|---|
| `allwinner,sun50i-h6` | Beelink GS1; OrangePi 3; OrangePi Lite2; OrangePi One Plus; Pine64 PINE H64 Model A; Pine64 PINE H64 Model B; TaiqiCat (TQC) A01; Tanix TX6; Tanix TX6 mini |
| `amlogic,g12a` | Amlogic Meson G12A U200 Development Board; Freebox Player Pop; Radxa Zero; SEI Robotics SEI510; Shenzhen Amediatech Technology Co., Ltd X96 Max |
| `amlogic,g12b` | BananaPi BPI-CM4IO Baseboard with BPI-CM4 Module; BananaPi M2S; Beelink GS-King X; Beelink GT-King; Beelink GT-King Pro; Dreambox One; Dreambox Two; Hardkernel ODROID-N2; Hardkernel ODROID-N2L; Hardkernel ODROID-N2Plus; Khadas VIM3; Libre Computer AML-A311D-CC Alta; MNT Reform 2 with BPI-CM4 Module; Radxa Zero2; Ugoos AM6 |
| `amlogic,meson-gxm` | Amlogic Meson GXM (S912) Q200 Development Board; Amlogic Meson GXM (S912) Q201 Development Board; Beelink GT1 Ultimate; Khadas VIM2; Libre Computer AML-S912-PC; MeCool KIII Pro; Minix Neo U9-H; NEXBOX A1; Tanix TX9 Pro; Tronsmart Vega S96; Ugoos AM3; WeTek Core 2 |
| `amlogic,sm1` | Banana Pi BPI-M2-PRO; Banana Pi BPI-M5; Hardkernel ODROID-C4; Hardkernel ODROID-HC4; Khadas VIM3L; Libre Computer AML-S905D3-CC Solitude; SEI Robotics SEI610; Shenzhen Amediatech Technology Co., Ltd X96 Air; Shenzhen CYX Industrial Co., Ltd A95XF3-AIR; Shenzhen Haochuangyi Technology Co., Ltd H96 Max |
| `brcm,bcm2711` | Raspberry Pi 4 Model B; Raspberry Pi 400; Raspberry Pi Compute Module 4 IO Board |
| `mediatek,mt8183` | Google burnet board; Google cozmo board; Google damu board; Google fennel sku1 board; Google fennel sku6 board; Google fennel sku7 board; Google fennel14 sku0 board; Google fennel14 sku2 board; Google juniper sku16 board; Google kappa board; Google katsu board; Google katsu sku38 board; Google kenzo sku17 board; Google makomo sku0 board; Google makomo sku1 board; Google pico board; Google pico6 board; Google willow board sku0; Google willow board sku1; MediaTek kakadu board; MediaTek kakadu board sku22; MediaTek kodama sku16 board; MediaTek kodama sku272 board; MediaTek kodama sku288 board; MediaTek kodama sku32 board; MediaTek krane sku0 board; MediaTek krane sku176 board |
| `mediatek,mt8186` | Google Magneton board; Google Ponyta sku0 board; Google Ponyta sku1 board; Google Rusty board; Google Steelix board; Google Tentacool board; Google Tentacruel board; Google Voltorb board; Google chinchou CZ1104CM2A/CZ1204CM2A; Google chinchou CZ1104FM2A/CZ1204FM2A; Google chinchou CZ1104FM2A/CZ1204FM2A/CZ1104CM2A/CZ1204CM2A; Google squirtle board |
| `qcom,apq8016` | Qualcomm Technologies, Inc. APQ 8016 SBC |
| `qcom,apq8096` | Qualcomm Technologies, Inc. DB820c |
| `qcom,msm8916` | Samsung Galaxy Tab A 8.0 (2015); Samsung Galaxy Tab A 9.7 (2015) |
| `qcom,qcm2290` | Qualcomm Technologies, Inc. Robotics RB1 |
| `qcom,sc7180` | Google CoachZ (rev1 - 2); Google CoachZ (rev1 - 2) with LTE; Google CoachZ (rev3+); Google CoachZ (rev3+) with LTE; Google Homestar (rev2); Google Homestar (rev3); Google Homestar (rev4+); Google Kingoftown; Google Lazor (rev1 - 2); Google Lazor (rev1 - 2) with KB Backlight; Google Lazor (rev1 - 2) with LTE; Google Lazor (rev10+); Google Lazor (rev10+) with KB Backlight; Google Lazor (rev10+) with LTE; Google Lazor (rev3 - 8); Google Lazor (rev3 - 8) with KB Backlight; Google Lazor (rev3 - 8) with LTE; Google Lazor (rev9); Google Lazor (rev9) with KB Backlight; Google Lazor (rev9) with LTE; Google Lazor Limozeen (rev10+); Google Lazor Limozeen (rev4 - rev8); Google Lazor Limozeen (rev9); Google Lazor Limozeen without Touchscreen (rev10+); Google Lazor Limozeen without Touchscreen (rev4); Google Lazor Limozeen without Touchscreen (rev5 - rev8); Google Lazor Limozeen without Touchscreen (rev9); Google Pazquel (Parade); Google Pazquel (Parade,LTE); Google Pazquel (Parade,WIFI-only); Google Pazquel (TI); Google Pazquel (TI,LTE); Google Pompom (rev1); Google Pompom (rev1) with LTE; Google Pompom (rev2); Google Pompom (rev2) with LTE; Google Pompom (rev3+); Google Pompom (rev3+) with LTE; Google Quackingstick (rev0+); Google Quackingstick (rev0+) with LTE; Google Trogdor (rev1+); Google Trogdor (rev1+) with LTE; Google Wormdingler rev1+ (BOE, rt5682s); Google Wormdingler rev1+ (INX, rt5682s); Google Wormdingler rev1+ BOE panel board; Google Wormdingler rev1+ INX panel board; Qualcomm Technologies, Inc. SC7180 IDP |
| `qcom,sc8280xp` | Lenovo ThinkPad X13s |
| `qcom,sdm845` | Qualcomm Technologies, Inc. SDM845 MTP; SHIFT SHIFT6mq; Thundercomm Dragonboard 845c |
| `qcom,x1e80100` | Dell XPS 13 9345; Lenovo ThinkPad T14s Gen 6 (LCD); Lenovo ThinkPad T14s Gen 6 (OLED); Lenovo Yoga Slim 7x; Qualcomm Technologies, Inc. Hamoa IoT EVK; Qualcomm Technologies, Inc. X1E80100 CRD; Qualcomm Technologies, Inc. X1E80100 QCP |
| `qcom,x1p42100` | Qualcomm Technologies, Inc. Purwa IoT EVK; Qualcomm Technologies, Inc. X1P42100 CRD |
| `rockchip,rk3326` | GameForce Chi |
| `rockchip,rk3399` | 96boards RK3399 Ficus; 96boards Rock960; Excavator-RK3399 Board; Firefly ROC-RK3399-PC Board; Firefly ROC-RK3399-PC Mezzanine Board; Firefly ROC-RK3399-PC-PLUS Board; Firefly-RK3399 Board; FriendlyARM NanoPi NEO4; FriendlyElec NanoPC-T4; FriendlyElec NanoPi M4; FriendlyElec NanoPi M4B; Google Bob; Google Kevin; Google Scarlet; Hugsun X99 TV BOX; Khadas Edge; Khadas Edge-Captain; Khadas Edge-V; Leez RK3399 P710; OPEN AI LAB EAIDK-610; Orange Pi RK3399 Board; Pine64 Pinebook Pro; Pine64 RockPro64 v2.0; Pine64 RockPro64 v2.1; Radxa ROCK 4C+; Radxa ROCK 4SE; Radxa ROCK Pi 4A; Radxa ROCK Pi 4A+; Radxa ROCK Pi 4B; Radxa ROCK Pi 4B+; Radxa ROCK Pi 4C; Rockchip RK3399 EVB IND LPDDR4 Board; Sapphire-RK3399 Board; Theobroma Systems RK3399-Q7 SoM |
| `rockchip,rk3566` | Anbernic RG353PS; BigTreeTech CB2; BigTreeTech Pi 2; EmbedFire LubanCat 1; Firefly Station M2; Hardkernel ODROID-M1S; LCKFB Taishan Pi RK3566; Pine64 Quartz64 Model A; Pine64 Quartz64 Model B; Pine64 SOQuartz on Blade carrier board; Pine64 SOQuartz on CM4-IO carrier board; Pine64 SOQuartz on Model A carrier board; Powkiddy RGB10MAX3; Powkiddy RGB20SX; Powkiddy RGB30; Radxa Compute Module 3(CM3) IO Board; Radxa ROCK 3C; Radxa ZERO 3E; Radxa ZERO 3W; Rockchip RK3566 BOX DEMO Board; Xunlong Orange Pi 3B v1.1; Xunlong Orange Pi 3B v2.1 |
| `rockchip,rk3568` | 9Tripod X3568 v4; Ariaboard Photonicat; Bananapi-R2 Pro (RK3568) DDR4 Board; EmbedFire LubanCat 2; Firefly Station P2; FriendlyElec NanoPi R5C; FriendlyElec NanoPi R5S; Graperain G3568 v2; HINLINK H66K; HINLINK H68K; Hardkernel ODROID-M1; LincPlus LincStation E1; LinkEase EasePi R1; Radxa CM3J on RPi CM4 IO Board; Radxa ROCK 3A; Radxa ROCK 3B; WolfVision PF5 |
| `rockchip,rk3576` | 100ASK DshanPi A1 board; ArmSoM CM5-IO; ArmSoM Sige5; FriendlyElec NanoPi M5; FriendlyElec NanoPi R76S; Khadas Edge-2L; Luckfox Omni3576 Carrier Board; Radxa ROCK 4D; Rockchip RK3576 EVB V10 Board; Rockchip RK3576 EVB2 V10 Board |
| `rockchip,rk3588` | ArmSoM Sige7; ArmSoM W3; CoolPi CM5 GenBook; EmbedFire LubanCat 5IO; Firefly ITX-3588J; Firefly ROC-RK3588-RT; FriendlyElec CM3588 NAS; FriendlyElec NanoPC-T6; FriendlyElec NanoPC-T6 LTS; H96 Max V58 TV Box; MNT Reform 2 with RCORE RK3588 Module; RK3588 CoolPi CM5 EVB; Radxa ROCK 5 ITX; Radxa ROCK 5B; Radxa ROCK 5B+; Radxa ROCK 5T; Rockchip RK3588 EVB1 V10 Board; Rockchip RK3588 EVB2 V10 Board; Theobroma Systems RK3588-Q7 SoM on Haikou devkit; Theobroma Systems RK3588-SBC Jaguar; Vicharak Axon; Xunlong Orange Pi 5 Max; Xunlong Orange Pi 5 Plus; Xunlong Orange Pi 5 Ultra; Youyeetoo YY3588 |
| `rockchip,rk3588s` | EmbedFire LubanCat-4; Firefly Station M3; FriendlyElec NanoPi M6; FriendlyElec NanoPi R6C; FriendlyElec NanoPi R6S; Hardkernel ODROID-M2; Indiedroid Nova; Khadas Edge2; RK3588S CoolPi 4 Model B; Radxa Compute Module 5 (CM5) IO Board; Radxa ROCK 5A; Radxa ROCK 5C; Xunlong Orange Pi 5; Xunlong Orange Pi 5 Pro; Xunlong Orange Pi 5B; Xunlong Orange Pi CM5 Base |

## One step away

Machines that lack a single driver, or a single file of firmware for their GPU.

| Device or file | Machines |
|---|---|
| `leadtek,ltk050h3148w` | 5 |
| `mediatek,mt8173-gpu` | 4 |
| `qcom/x1e80100/microsoft/qcdxkmsuc8380.mbn` | 4 |
| `anbernic,rg353p-panel` | 3 |
| `elida,kd35t133` | 3 |
| `anbernic,rg-arc-panel` | 2 |
| `boe,th101mb31ig002-28a` | 2 |
| `brcm,bcm2712-iommu` | 2 |
| `feiyang,fy07024di26a30d` | 2 |
| `khadas,ts050` | 2 |
| `leadtek,ltk050h3146w-a2` | 2 |
| `qcom/x1p42100/ASUSTeK/zenbook-a14/qcdxkmsucpurwa.mbn` | 2 |
| `admatec,9904379` | 1 |
| `anbernic,panel-vita-pro` | 1 |
| `anbernic,rg351v-panel` | 1 |
| `elida,kd50t048a` | 1 |
| `huiling,hl055fhav028c` | 1 |
| `leadtek,ltk050h3146w` | 1 |
| `leadtek,ltk500hd1829` | 1 |
| `nvidia,tegra124-pwm` | 1 |
| `powkiddy,rk2023-panel` | 1 |
| `powkiddy,x55-panel` | 1 |
| `qcom/sc7180/acer/aspire1/qcdxkmsuc7180.mbn` | 1 |
| `qcom/sc7180/ecs/liva-qc710/qcdxkmsuc7180.mbn` | 1 |
| `qcom/sc8180x/LENOVO/82AK/qcdxkmsuc8180.mbn` | 1 |
| `qcom/sc8180x/qcdxkmsuc8180.mbn` | 1 |
| `qcom/sc8280xp/HUAWEI/gaokun3/qcdxkmsuc8280.mbn` | 1 |
| `qcom/sc8280xp/MICROSOFT/SurfacePro9/qcdxkmsuc8280.mbn` | 1 |
| `qcom/sc8280xp/microsoft/blackrock/qcdxkmsuc8280.mbn` | 1 |
| `qcom/sc8280xp/qcdxkmsuc8280.mbn` | 1 |
| `qcom/sdm850/HUAWEI/AL09/qcdxkmsuc850.mbn` | 1 |
| `qcom/sdm850/LENOVO/81JL/qcdxkmsuc850.mbn` | 1 |
| `qcom/x1e80100/ASUSTeK/vivobook-s15/qcdxkmsuc8380.mbn` | 1 |
| `qcom/x1e80100/ASUSTeK/zenbook-a14/qcdxkmsuc8380.mbn` | 1 |
| `qcom/x1e80100/HONOR/MRO-XXX/qcdxkmsuc8380.mbn` | 1 |
| `qcom/x1e80100/LENOVO/91B6/qcdxkmsuc8380.mbn` | 1 |
| `qcom/x1e80100/Medion/sprchrgd-14-s1/qcdxkmsuc8380.mbn` | 1 |
| `qcom/x1e80100/Thundercomm/DEVKIT/qcdxkmsuc8380.mbn` | 1 |
| `qcom/x1e80100/dell/inspiron-14-plus-7441/qcdxkmsuc8380.mbn` | 1 |
| `qcom/x1e80100/dell/latitude-7455/qcdxkmsuc8380.mbn` | 1 |
| `qcom/x1e80100/hp/elitebook-ultra-g1q/qcdxkmsuc8380.mbn` | 1 |
| `qcom/x1e80100/hp/omnibook-x14/qcdxkmsuc8380.mbn` | 1 |
| `qcom/x1p42100/ASUSTeK/vivobook-s15/qcdxkmsucpurwa.mbn` | 1 |
| `qcom/x1p42100/LENOVO/21NH/qcdxkmsucpurwa.mbn` | 1 |
| `qcom/x1p42100/Microsoft/Surface12/qcdxkmsucpurwa.mbn` | 1 |
| `qcom/x1p42100/hp/omnibook-x14/qcdxkmsucpurwa.mbn` | 1 |
| `samsung,ams495qa01` | 1 |
| `starry,himax83102-j02` | 1 |
| `starry,ili9882t` | 1 |
| `wanchanglong,w552793baa` | 1 |
| `xinpeng,xpp055c272` | 1 |

## Left out

By the first thing they lack in their device tree.

| Reason | Machines |
|---|---|
| Without storage | 150 |
| Without a USB port | 64 |
| Without a screen or an output for one | 656 |
| Without a GPU | 25 |
| With a GPU that stops before OpenGL ES 3 | 215 |
