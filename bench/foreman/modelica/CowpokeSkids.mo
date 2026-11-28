within ;
package CowpokeSkids "Pump skids on drives, from the Modelica Standard Library, for Foreman's twins"

  model CentrifugalSkid
    "VFD centrifugal pump: suction tank and strainer, pump, pipe, throttle valve"
    extends Modelica.Icons.Example;
    extends VfdMotor(speedTable = [0, 45; 120, 45; 120.01, 40; 240, 40; 240.01, 50; 360, 50]);
    import Modelica.Units.SI;
    replaceable package Medium = Modelica.Media.Water.ConstantPropertyLiquidWater;

    // --- what a run varies -------------------------------------------------------------------
    parameter Real wear = 0 "Impeller wear: share of head lost at every flow (0 healthy)";
    parameter Real drag = 0 "Bearing drag, N·m per rad/s (0 healthy; ~0.1 is a bad bearing)";
    parameter Real valveOpen = 1 "Throttle valve opening after tFault (1 healthy)";
    parameter Real suctionDrop = 0 "The suction tank's pressure falls this much (bar) over 10 min from tFault";
    parameter Real strainerClog = 1 "The suction strainer's resistance grows to this many times over 10 min from tFault";
    parameter SI.Time tFault = 1e9 "When drag, the valve, the tank and the strainer change";
    // --- the plant's sizes (randomised by skids.py --random) --------------------------------
    parameter Real headScale = 1 "The pump's head curve, scaled (a different impeller)";
    parameter SI.Length pipeLength = 100;
    parameter SI.Diameter pipeDiameter = 0.15;
    parameter SI.Pressure valveDp = 2e5 "Throttle valve ΔP at 35 kg/s, fully open";
    parameter SI.Pressure tankP = 1.2e5 "Suction tank";
    parameter SI.Pressure sinkP = 2e5 "Where the pump delivers to";

    inner Modelica.Fluid.System system(energyDynamics = Modelica.Fluid.Types.Dynamics.SteadyState,
      massDynamics = Modelica.Fluid.Types.Dynamics.SteadyState, m_flow_start = 30);
    Modelica.Mechanics.Rotational.Components.Inertia pumpInertia(J = 0.3);
    Modelica.Mechanics.Rotational.Sources.Torque bearing(useSupport = false) "A failing bearing's drag";
    Modelica.Blocks.Sources.RealExpression bearingTorque(y = -(if time > tFault then drag else 0) * pumpInertia.w);

    Real ramp = if time > tFault then min(1, (time - tFault) / 600) else 0 "A fault coming in over 10 min";
    Modelica.Fluid.Sources.Boundary_pT tank(redeclare package Medium = Medium, use_p_in = true, nPorts = 1);
    Modelica.Blocks.Sources.RealExpression tankPressure(y = tankP - suctionDrop * 1e5 * ramp);
    Loss strainer(redeclare package Medium = Medium, m_flow_start = 30) "≈0.05 bar at 35 kg/s, clean";
    Modelica.Blocks.Sources.RealExpression strainerK(y = 4 * (1 + (strainerClog - 1) * ramp));
    Modelica.Fluid.Machines.Pump pump(redeclare package Medium = Medium,
      N_nominal = 1500, m_flow_start = 30, p_a_start = 1.2e5, p_b_start = 4e5,
      redeclare function flowCharacteristic =
        Modelica.Fluid.Machines.BaseClasses.PumpCharacteristics.quadraticFlow(
          V_flow_nominal = {0, 0.03, 0.06}, head_nominal = {50, 42, 25} * headScale * (1 - wear)),
      redeclare function efficiencyCharacteristic =
        Modelica.Fluid.Machines.BaseClasses.PumpCharacteristics.constantEfficiency(eta_nominal = 0.75));
    // Cavitation: when the suction head available falls below what the pump needs (NPSHr, rising with
    // flow²), vapour bubbles cost head, raggedly. Modelled as head lost after the impeller: the
    // discharge transmitter reads the pump's effective outlet.
    SI.Position NPSHa = (pump.port_a.p - 2.34e3) / (995 * 9.81) "Suction head available (water at 20 °C)";
    SI.Position NPSHr = 3 + 4 * (pump.m_flow / 995 / 0.03) ^ 2 "Suction head the pump needs";
    Real rag = (sin(2 * Modelica.Constants.pi * 1.3 * time) + sin(2 * Modelica.Constants.pi * 2.9 * time + 1)
      + sin(2 * Modelica.Constants.pi * 0.71 * time + 2)) / 2.1 "Collapsing bubbles: irregular, but no events";
    Loss cavitation(redeclare package Medium = Medium, m_flow_start = 30);
    Modelica.Blocks.Sources.RealExpression cavitationHead(y = 995 * 9.81 * 4 * max(0, NPSHr - NPSHa) * (1 + 0.3 * rag));
    Modelica.Blocks.Sources.RealExpression noK(y = 0);
    Modelica.Fluid.Pipes.StaticPipe pipe(redeclare package Medium = Medium, length = pipeLength, diameter = pipeDiameter);
    Modelica.Fluid.Valves.ValveIncompressible valve(redeclare package Medium = Medium,
      CvData = Modelica.Fluid.Types.CvTypes.OpPoint, dp_nominal = valveDp, m_flow_nominal = 35);
    Modelica.Blocks.Sources.RealExpression opening(y = if time > tFault then valveOpen else 1);
    Modelica.Fluid.Sources.FixedBoundary sink(redeclare package Medium = Medium, p = sinkP, nPorts = 1);

    // --- what the skid's instruments read --------------------------------------------------
    output Real suction_bar = pump.port_a.p / 1e5;
    output Real discharge_bar = cavitation.port_b.p / 1e5;
    output Real flow_m3h = pump.m_flow / pump.rho_nominal * 3600;
    output Real speed_rpm = pump.N;
    output Real npsh_margin_m = NPSHa - NPSHr;
  equation
    connect(aimc.flange, pumpInertia.flange_a);
    connect(pumpInertia.flange_b, pump.shaft);
    connect(bearing.flange, pumpInertia.flange_b);
    connect(bearingTorque.y, bearing.tau);
    connect(tankPressure.y, tank.p_in);
    connect(tank.ports[1], strainer.port_a);
    connect(strainerK.y, strainer.k);
    connect(noK.y, strainer.dpExtra);
    connect(strainer.port_b, pump.port_a);
    connect(pump.port_b, cavitation.port_a);
    connect(noK.y, cavitation.k);
    connect(cavitationHead.y, cavitation.dpExtra);
    connect(cavitation.port_b, pipe.port_a);
    connect(pipe.port_b, valve.port_a);
    connect(valve.port_b, sink.ports[1]);
    connect(opening.y, valve.opening);
    annotation (experiment(StopTime = 360, Interval = 0.1));
  end CentrifugalSkid;

  model Loss "A pressure loss set from outside: dp = k·m_flow·|m_flow| + dpExtra"
    extends Modelica.Fluid.Interfaces.PartialTwoPortTransport;
    Modelica.Blocks.Interfaces.RealInput k "Pa per (kg/s)²";
    Modelica.Blocks.Interfaces.RealInput dpExtra "Pa";
  equation
    dp = k * m_flow * abs(m_flow) + dpExtra;
    port_a.h_outflow = inStream(port_b.h_outflow);
    port_b.h_outflow = inStream(port_a.h_outflow);
  end Loss;

  model PDPump "A rotary positive-displacement pump (lobe, gear): flow = displacement·speed − slip·ΔP"
    extends Modelica.Fluid.Interfaces.PartialTwoPortTransport;
    import Modelica.Units.SI;
    parameter SI.Volume D "Displacement per revolution";
    parameter Real slip(unit = "m3/(s.Pa)") "Volume flow lost back through the clearances per Pa of ΔP";
    parameter Real slipFactor = 1 "1 healthy; worn lobes or a leaking pump slip more";
    parameter Real etaMech = 0.9 "Mechanical efficiency";
    parameter Real friction(unit = "N.m.s/rad") = 0.02 "Viscous friction on the shaft";
    Modelica.Mechanics.Rotational.Interfaces.Flange_a shaft;
    SI.AngularVelocity w = der(shaft.phi);
    SI.Pressure dpPump = -dp "Pressure the pump raises";
    SI.VolumeFlowRate V = m_flow / Medium.density(state_a);
  equation
    V = D * w / (2 * Modelica.Constants.pi) - slip * slipFactor * dpPump;
    shaft.tau = D * dpPump / (2 * Modelica.Constants.pi) / etaMech + friction * w;
    port_a.h_outflow = inStream(port_b.h_outflow);
    port_b.h_outflow = inStream(port_a.h_outflow);
  end PDPump;

  partial model VfdMotor "Speed table → V/Hz inverter → the library's 18.5 kW squirrel-cage motor → flange"
    import Modelica.Units.SI;
    parameter Real speedTable[:, 2] = [0, 50; 1e6, 50] "Speed reference, Hz, against time";
    parameter SI.Time tRamp = 6 "Speed ramps take this long";
    parameter SI.Voltage VNominal = 100;
    parameter SI.Frequency fNominal = 50;
    parameter Modelica.Electrical.Machines.Utilities.ParameterRecords.IM_SquirrelCageData aimcData;
    // The drive's DC bus: the rectified supply, drooping a little with load. The inverter can't put out
    // more than the bus allows (line RMS ≈ Vdc/√2), so in a sag a fast motor loses flux.
    parameter SI.Voltage VdcNominal = 1.45 * VNominal "≈ 3 % headroom at full speed";
    parameter Real sagDepth = 0 "Supply sag: share of the bus lost (0 healthy)";
    parameter SI.Time tSag = 1e9;
    parameter SI.Time sagLength = 0.5;
    parameter SI.Resistance Rbus = 0.035 "Bus droop: ~3 % at the motor's 18.5 kW";
    SI.Power Pin = signalVoltage.v * currentRMS.plug_p.pin.i "Power into the motor";
    Modelica.Blocks.Continuous.FirstOrder bus(T = 0.05, initType = Modelica.Blocks.Types.Init.InitialOutput, y_start = VdcNominal)
      "The bus capacitors";
    Modelica.Blocks.Sources.RealExpression busIn(y = VdcNominal * (1 - (if time > tSag and time < tSag + sagLength then sagDepth else 0))
      - Rbus * Pin / VdcNominal);
    Real busLimit = min(1, bus.y / sqrt(2) / max(1, VNominal * vfController.u / fNominal)) "1 unless the bus can't make the voltage";
    Modelica.Blocks.Sources.TimeTable speedRef(table = speedTable);
    Modelica.Blocks.Continuous.FirstOrder rampFilter(T = tRamp / 4, initType = Modelica.Blocks.Types.Init.InitialOutput, y_start = speedTable[1, 2]);
    Modelica.Electrical.Machines.Utilities.VfController vfController(final m = 3, VNominal = VNominal, fNominal = fNominal);
    Modelica.Electrical.Polyphase.Sources.SignalVoltage signalVoltage(final m = 3);
    Modelica.Electrical.Polyphase.Basic.Star star(final m = 3);
    Modelica.Electrical.Analog.Basic.Ground ground;
    Modelica.Electrical.Machines.Sensors.CurrentQuasiRMSSensor currentRMS;
    Modelica.Electrical.Machines.Sensors.VoltageQuasiRMSSensor voltageRMS;
    Modelica.Electrical.Machines.Utilities.TerminalBox terminalBox(terminalConnection = "Y");
    Modelica.Electrical.Machines.BasicMachines.InductionMachines.IM_SquirrelCage aimc(
      p = aimcData.p, fsNominal = aimcData.fsNominal, Rs = aimcData.Rs, TsRef = aimcData.TsRef,
      alpha20s = aimcData.alpha20s, Lszero = aimcData.Lszero, Lssigma = aimcData.Lssigma,
      Jr = aimcData.Jr, Js = aimcData.Js, frictionParameters = aimcData.frictionParameters,
      phiMechanical(fixed = true), wMechanical(fixed = true, start = 2 * Modelica.Constants.pi * speedTable[1, 2] / aimcData.p * 0.98),
      statorCoreParameters = aimcData.statorCoreParameters, strayLoadParameters = aimcData.strayLoadParameters,
      Lm = aimcData.Lm, Lrsigma = aimcData.Lrsigma, Rr = aimcData.Rr, TrRef = aimcData.TrRef,
      TsOperational = 293.15, alpha20r = aimcData.alpha20r, TrOperational = 293.15);
    output Real freq_hz = vfController.u;
    output Real current_a = currentRMS.I;
    output Real out_voltage = voltageRMS.V;
    output Real dc_bus = bus.y;
  initial equation
    aimc.is[1:2] = zeros(2);
    aimc.ir = zeros(2);
  equation
    connect(speedRef.y, rampFilter.u);
    connect(rampFilter.y, vfController.u);
    signalVoltage.v = vfController.y * busLimit;
    connect(busIn.y, bus.u);
    connect(signalVoltage.plug_n, star.plug_p);
    connect(star.pin_n, ground.p);
    connect(signalVoltage.plug_p, currentRMS.plug_p);
    connect(currentRMS.plug_n, terminalBox.plugSupply);
    connect(voltageRMS.plug_p, currentRMS.plug_n);
    connect(voltageRMS.plug_n, star.plug_p);
    connect(terminalBox.plug_sn, aimc.plug_sn);
    connect(terminalBox.plug_sp, aimc.plug_sp);
  end VfdMotor;

  model LobeSkid "VFD lobe pump (4:1 gearbox) pushing product through a pipe, a heat exchanger and a valve"
    extends Modelica.Icons.Example;
    extends VfdMotor(speedTable = [0, 45; 120, 45; 120.01, 40; 240, 40; 240.01, 50; 360, 50]);
    import Modelica.Units.SI;
    replaceable package Medium = Modelica.Media.Water.ConstantPropertyLiquidWater;
    parameter Real lobeWear = 1 "Slip factor: 1 healthy, more as the lobes wear";
    parameter Real slipHealthy(unit = "m3/(s.Pa)") = 1.2e-9 "The pump's slip when new";
    parameter SI.Length pipeLength = 60;
    parameter SI.Diameter pipeDiameter = 0.065;
    parameter Real exchangerZeta = 40 "The heat exchanger's loss coefficient";
    parameter SI.Pressure sinkP = 1.5e5;
    parameter Real valveOpen = 1 "Outlet valve opening after tFault (a partial blockage below 1)";
    parameter SI.Time tFault = 1e9;
    inner Modelica.Fluid.System system(energyDynamics = Modelica.Fluid.Types.Dynamics.SteadyState,
      massDynamics = Modelica.Fluid.Types.Dynamics.SteadyState, m_flow_start = 7);
    Modelica.Mechanics.Rotational.Components.IdealGear gearbox(ratio = 4);
    Modelica.Mechanics.Rotational.Components.Inertia pumpInertia(J = 0.5);
    Modelica.Fluid.Sources.FixedBoundary tank(redeclare package Medium = Medium, p = 1.1e5, nPorts = 1);
    PDPump pump(redeclare package Medium = Medium, D = 1.2e-3, slip = slipHealthy, slipFactor = lobeWear,
      m_flow_start = 7, dp_start = -4e5);
    Modelica.Fluid.Pipes.StaticPipe pipe(redeclare package Medium = Medium, length = pipeLength, diameter = pipeDiameter);
    Modelica.Fluid.Fittings.SimpleGenericOrifice exchanger(redeclare package Medium = Medium, diameter = 0.05, zeta = exchangerZeta);
    Modelica.Fluid.Valves.ValveIncompressible valve(redeclare package Medium = Medium,
      CvData = Modelica.Fluid.Types.CvTypes.OpPoint, dp_nominal = 1e5, m_flow_nominal = 7);
    Modelica.Blocks.Sources.RealExpression opening(y = if time > tFault then valveOpen else 1);
    Modelica.Fluid.Sources.FixedBoundary sink(redeclare package Medium = Medium, p = sinkP, nPorts = 1);
    output Real suction_bar = pump.port_a.p / 1e5;
    output Real discharge_bar = pump.port_b.p / 1e5;
    output Real flow_m3h = pump.V * 3600;
  equation
    connect(aimc.flange, gearbox.flange_a);
    connect(gearbox.flange_b, pumpInertia.flange_a);
    connect(pumpInertia.flange_b, pump.shaft);
    connect(tank.ports[1], pump.port_a);
    connect(pump.port_b, pipe.port_a);
    connect(pipe.port_b, exchanger.port_a);
    connect(exchanger.port_b, valve.port_a);
    connect(valve.port_b, sink.ports[1]);
    connect(opening.y, valve.opening);
    annotation (experiment(StopTime = 360, Interval = 0.1));
  end LobeSkid;

  model HydraulicUnit "Fixed-speed gear pump, relief valve at 190 bar, a load valve stepping every minute"
    extends Modelica.Icons.Example;
    extends VfdMotor(speedTable = [0, 50; 1e6, 50]);
    import Modelica.Units.SI;
    replaceable package Medium = Modelica.Media.Water.ConstantPropertyLiquidWater;
    parameter Real leakage = 1 "Slip factor: 1 healthy, more as the pump leaks inside";
    parameter Real loadCycle[:, 2] = [0, 0.02; 9, 0.02; 9.01, 1.0; 19, 1.0; 19.01, 0.9; 29, 0.9;
      29.01, 0.85; 39, 0.85; 39.01, 0.9; 49, 0.9; 49.01, 0.95; 60, 0.95]
      "Load valve opening over the 60 s cycle: shut (the relief valve takes the flow), then ~112-155 bar";
    inner Modelica.Fluid.System system(energyDynamics = Modelica.Fluid.Types.Dynamics.SteadyState,
      massDynamics = Modelica.Fluid.Types.Dynamics.SteadyState, m_flow_start = 0.4);
    Modelica.Mechanics.Rotational.Components.Inertia pumpInertia(J = 0.05);
    Modelica.Fluid.Sources.FixedBoundary tank(redeclare package Medium = Medium, p = 1e5, nPorts = 3);
    PDPump pump(redeclare package Medium = Medium, D = 20e-6, slip = 1.5e-12, slipFactor = leakage,
      m_flow_start = 0.4, dp_start = -150e5);
    Modelica.Fluid.Valves.ValveIncompressible relief(redeclare package Medium = Medium,
      CvData = Modelica.Fluid.Types.CvTypes.OpPoint, dp_nominal = 10e5, m_flow_nominal = 0.4);
    Modelica.Blocks.Sources.RealExpression reliefOpening(y = min(1, max(1e-4, (pump.port_b.p - 185e5) / 10e5)));
    Modelica.Fluid.Valves.ValveIncompressible load(redeclare package Medium = Medium,
      CvData = Modelica.Fluid.Types.CvTypes.OpPoint, dp_nominal = 120e5, m_flow_nominal = 0.49);
    Modelica.Blocks.Sources.CombiTimeTable loadOpening(table = loadCycle, extrapolation = Modelica.Blocks.Types.Extrapolation.Periodic);
    Modelica.Fluid.Sensors.VolumeFlowRate loadFlow(redeclare package Medium = Medium);
    output Real discharge_bar = pump.port_b.p / 1e5;
    output Real flow_pump_lmin = pump.V * 60000 "A meter at the pump's outlet";
    output Real flow_load_lmin = loadFlow.V_flow * 60000 "A meter after the relief valve's tee, as on the UCI rig";
  equation
    connect(aimc.flange, pumpInertia.flange_a);
    connect(pumpInertia.flange_b, pump.shaft);
    connect(tank.ports[1], pump.port_a);
    connect(pump.port_b, relief.port_a);
    connect(relief.port_b, tank.ports[2]);
    connect(pump.port_b, loadFlow.port_a);
    connect(loadFlow.port_b, load.port_a);
    connect(load.port_b, tank.ports[3]);
    connect(reliefOpening.y, relief.opening);
    connect(loadOpening.y[1], load.opening);
    annotation (experiment(StopTime = 120, Interval = 0.1));
  end HydraulicUnit;

end CowpokeSkids;
