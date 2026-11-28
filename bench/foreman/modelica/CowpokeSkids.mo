within ;
package CowpokeSkids "Pump skids on drives, from the Modelica Standard Library, for Foreman's twins"

  model CentrifugalSkid
    "V/Hz inverter, squirrel-cage motor, centrifugal pump, pipe, throttle valve"
    extends Modelica.Icons.Example;
    import Modelica.Units.SI;
    replaceable package Medium = Modelica.Media.Water.ConstantPropertyLiquidWater;

    // --- what a run varies -------------------------------------------------------------------
    parameter Real wear = 0 "Impeller wear: share of head lost at every flow (0 healthy)";
    parameter Real drag = 0 "Bearing drag, N·m per rad/s (0 healthy; ~0.1 is a bad bearing)";
    parameter Real valveOpen = 1 "Throttle valve opening after tFault (1 healthy)";
    parameter SI.Time tFault = 1e9 "When drag and the valve change";
    parameter SI.Time tRamp = 6 "Speed ramps take this long";
    parameter Real speedTable[:, 2] = [0, 45; 120, 45; 120.01, 40; 240, 40; 240.01, 50; 360, 50]
      "Speed reference, Hz, against time";

    // --- the plant ---------------------------------------------------------------------------
    parameter SI.Voltage VNominal = 100 "Motor (the library's 18.5 kW test machine)";
    parameter SI.Frequency fNominal = 50;
    parameter Modelica.Electrical.Machines.Utilities.ParameterRecords.IM_SquirrelCageData aimcData;

    inner Modelica.Fluid.System system(energyDynamics = Modelica.Fluid.Types.Dynamics.SteadyState,
      massDynamics = Modelica.Fluid.Types.Dynamics.SteadyState, m_flow_start = 30);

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

    Modelica.Mechanics.Rotational.Components.Inertia pumpInertia(J = 0.3);
    Modelica.Mechanics.Rotational.Sources.Torque bearing(useSupport = false) "A failing bearing's drag";
    Modelica.Blocks.Sources.RealExpression bearingTorque(y = -(if time > tFault then drag else 0) * pumpInertia.w);

    Modelica.Fluid.Sources.FixedBoundary tank(redeclare package Medium = Medium, p = 1.2e5, nPorts = 1);
    Modelica.Fluid.Machines.Pump pump(redeclare package Medium = Medium,
      N_nominal = 1500, m_flow_start = 30, p_a_start = 1.2e5, p_b_start = 4e5,
      redeclare function flowCharacteristic =
        Modelica.Fluid.Machines.BaseClasses.PumpCharacteristics.quadraticFlow(
          V_flow_nominal = {0, 0.03, 0.06}, head_nominal = {50, 42, 25} * (1 - wear)),
      redeclare function efficiencyCharacteristic =
        Modelica.Fluid.Machines.BaseClasses.PumpCharacteristics.constantEfficiency(eta_nominal = 0.75));
    Modelica.Fluid.Pipes.StaticPipe pipe(redeclare package Medium = Medium, length = 100, diameter = 0.15);
    Modelica.Fluid.Valves.ValveIncompressible valve(redeclare package Medium = Medium,
      CvData = Modelica.Fluid.Types.CvTypes.OpPoint, dp_nominal = 2e5, m_flow_nominal = 35);
    Modelica.Blocks.Sources.RealExpression opening(y = if time > tFault then valveOpen else 1);
    Modelica.Fluid.Sources.FixedBoundary sink(redeclare package Medium = Medium, p = 2e5, nPorts = 1);

    // --- what the skid's instruments read --------------------------------------------------
    output Real freq_hz = vfController.u;
    output Real current_a = currentRMS.I;
    output Real out_voltage = voltageRMS.V;
    output Real suction_bar = pump.port_a.p / 1e5;
    output Real discharge_bar = pump.port_b.p / 1e5;
    output Real flow_m3h = pump.m_flow / pump.rho_nominal * 3600;
    output Real speed_rpm = pump.N;
  initial equation
    aimc.is[1:2] = zeros(2);
    aimc.ir = zeros(2);
  equation
    connect(speedRef.y, rampFilter.u);
    connect(rampFilter.y, vfController.u);
    connect(vfController.y, signalVoltage.v);
    connect(signalVoltage.plug_n, star.plug_p);
    connect(star.pin_n, ground.p);
    connect(signalVoltage.plug_p, currentRMS.plug_p);
    connect(currentRMS.plug_n, terminalBox.plugSupply);
    connect(voltageRMS.plug_p, currentRMS.plug_n);
    connect(voltageRMS.plug_n, star.plug_p);
    connect(terminalBox.plug_sn, aimc.plug_sn);
    connect(terminalBox.plug_sp, aimc.plug_sp);
    connect(aimc.flange, pumpInertia.flange_a);
    connect(pumpInertia.flange_b, pump.shaft);
    connect(bearing.flange, pumpInertia.flange_b);
    connect(bearingTorque.y, bearing.tau);
    connect(tank.ports[1], pump.port_a);
    connect(pump.port_b, pipe.port_a);
    connect(pipe.port_b, valve.port_a);
    connect(valve.port_b, sink.ports[1]);
    connect(opening.y, valve.opening);
    annotation (experiment(StopTime = 360, Interval = 0.1));
  end CentrifugalSkid;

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
  initial equation
    aimc.is[1:2] = zeros(2);
    aimc.ir = zeros(2);
  equation
    connect(speedRef.y, rampFilter.u);
    connect(rampFilter.y, vfController.u);
    connect(vfController.y, signalVoltage.v);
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
    parameter Real valveOpen = 1 "Outlet valve opening after tFault (a partial blockage below 1)";
    parameter SI.Time tFault = 1e9;
    inner Modelica.Fluid.System system(energyDynamics = Modelica.Fluid.Types.Dynamics.SteadyState,
      massDynamics = Modelica.Fluid.Types.Dynamics.SteadyState, m_flow_start = 7);
    Modelica.Mechanics.Rotational.Components.IdealGear gearbox(ratio = 4);
    Modelica.Mechanics.Rotational.Components.Inertia pumpInertia(J = 0.5);
    Modelica.Fluid.Sources.FixedBoundary tank(redeclare package Medium = Medium, p = 1.1e5, nPorts = 1);
    PDPump pump(redeclare package Medium = Medium, D = 1.2e-3, slip = 1.2e-9, slipFactor = lobeWear,
      m_flow_start = 7, dp_start = -4e5);
    Modelica.Fluid.Pipes.StaticPipe pipe(redeclare package Medium = Medium, length = 60, diameter = 0.065);
    Modelica.Fluid.Fittings.SimpleGenericOrifice exchanger(redeclare package Medium = Medium, diameter = 0.05, zeta = 40);
    Modelica.Fluid.Valves.ValveIncompressible valve(redeclare package Medium = Medium,
      CvData = Modelica.Fluid.Types.CvTypes.OpPoint, dp_nominal = 1e5, m_flow_nominal = 7);
    Modelica.Blocks.Sources.RealExpression opening(y = if time > tFault then valveOpen else 1);
    Modelica.Fluid.Sources.FixedBoundary sink(redeclare package Medium = Medium, p = 1.5e5, nPorts = 1);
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
